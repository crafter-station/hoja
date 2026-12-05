use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use sha2::{Digest, Sha256};

use crate::cancel::CancelToken;
use crate::compile::{
    SourceKind, compile_dot_with_cancel, compile_markdown_with_cancel, compile_mermaid_with_cancel,
    compile_tex_with_cancel, compile_typst_with_cancel,
};
use crate::web_article;

pub const MAX_PDF_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_HTML_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy)]
pub struct ResolveOptions<'a> {
    pub quiet: bool,
    pub cancel: Option<&'a CancelToken>,
}

impl<'a> ResolveOptions<'a> {
    pub fn cli() -> Self {
        Self {
            quiet: false,
            cancel: None,
        }
    }

    pub fn tui(cancel: &'a CancelToken) -> Self {
        Self {
            quiet: true,
            cancel: Some(cancel),
        }
    }
}

#[derive(Debug)]
pub enum Fetched {
    Pdf,
    Html {
        body: Vec<u8>,
        final_url: String,
        content_type: Option<String>,
    },
}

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
    if location
        .chars()
        .any(|c| c.is_whitespace() || c.is_control())
    {
        bail!("redirect Location header contains invalid characters");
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
    if location.starts_with("//") {
        return Ok(format!("{scheme}:{location}"));
    }

    let rest = &base[scheme_len..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let origin = &base[..scheme_len + authority_end];
    let tail = &rest[authority_end..];

    if location.starts_with('/') {
        return Ok(format!("{origin}{location}"));
    }
    if location.starts_with('#') {
        return Ok(format!("{}{location}", strip_fragment(base)));
    }
    if location.starts_with('?') {
        let path = split_path_suffix(tail).0;
        let path = if path.is_empty() { "/" } else { path };
        return Ok(format!("{origin}{path}{location}"));
    }

    let base_path = split_path_suffix(tail).0;
    let dir = match base_path.rfind('/') {
        Some(idx) => &base_path[..=idx],
        None => "/",
    };
    let (location_path, suffix) = split_path_suffix(location);
    let resolved = normalize_redirect_path(&format!("{dir}{location_path}"));
    Ok(format!("{origin}{resolved}{suffix}"))
}

fn split_path_suffix(value: &str) -> (&str, &str) {
    match value.find(['?', '#']) {
        Some(idx) => (&value[..idx], &value[idx..]),
        None => (value, ""),
    }
}

fn normalize_redirect_path(path: &str) -> String {
    let trimmed = path.strip_prefix('/').unwrap_or(path);
    let mut segments: Vec<&str> = Vec::new();
    let parts: Vec<&str> = trimmed.split('/').collect();
    let last_idx = parts.len().saturating_sub(1);
    for (idx, &segment) in parts.iter().enumerate() {
        match segment {
            "." => {}
            ".." => {
                segments.pop();
            }
            "" if idx == last_idx => {}
            other => segments.push(other),
        }
    }
    if segments.is_empty() {
        return "/".to_string();
    }
    let mut out = String::with_capacity(path.len() + 1);
    for segment in &segments {
        out.push('/');
        out.push_str(segment);
    }
    if path.ends_with('/') || path.ends_with("/.") || path.ends_with("/..") {
        out.push('/');
    }
    out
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

#[allow(dead_code)]
pub fn download_pdf(url: &str, dest: &Path, max_bytes: u64) -> Result<()> {
    match fetch_remote(url, dest, max_bytes, 0, None)? {
        Fetched::Pdf => Ok(()),
        Fetched::Html { .. } => {
            bail!("returned an HTML page, not a PDF (login wall or landing page?)")
        }
    }
}

fn fetch_error(current: &str, err: &impl std::fmt::Display) -> anyhow::Error {
    anyhow!(
        "failed to fetch {}: {}",
        redact_url(current),
        error_detail(current, err)
    )
}

fn is_html_content_type(content_type: &str) -> bool {
    let lower = content_type.to_ascii_lowercase();
    lower.starts_with("text/html") || lower.starts_with("application/xhtml+xml")
}

fn looks_like_html(head: &[u8]) -> bool {
    let start = head
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or(head.len());
    let trimmed = &head[start..];
    if trimmed.starts_with(b"%PDF-") {
        return false;
    }
    let window = &trimmed[..trimmed.len().min(512)];
    let prefix = String::from_utf8_lossy(window)
        .trim_start()
        .to_ascii_lowercase();
    ["<!doctype html", "<html", "<head", "<body"]
        .iter()
        .any(|marker| prefix.starts_with(marker))
}

fn is_html_response(head: &[u8], content_type: Option<&str>) -> bool {
    content_type.is_some_and(is_html_content_type) || looks_like_html(head)
}

fn next_hop(current: &str, seen_https: &mut bool, location: &str) -> Result<String> {
    let next = resolve_location(current, location)?;
    validate_remote_url(&next)?;
    check_redirect(*seen_https, &next)?;
    *seen_https |= next.to_ascii_lowercase().starts_with("https://");
    Ok(next)
}

fn ureq_agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .max_redirects(0)
        .https_only(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(300)))
        .user_agent(concat!("hoja/", env!("CARGO_PKG_VERSION")))
        .http_status_as_error(false)
        .build();
    ureq::Agent::new_with_config(config)
}

pub fn fetch_remote(
    url: &str,
    pdf_dest: &Path,
    max_pdf: u64,
    max_html: u64,
    cancel: Option<&CancelToken>,
) -> Result<Fetched> {
    if let Some(token) = cancel {
        token.check()?;
    }
    validate_remote_url(url)?;

    let mut current = url.trim().to_string();
    let mut seen_https = current.to_ascii_lowercase().starts_with("https://");
    let mut hops = 0usize;

    // Intentional local-CLI behavior, like curl: no private-IP blocking so
    // intranet PDFs work. Redirects are followed by hand so an HTTPS->HTTP
    // downgrade is always refused.
    let mut resp = loop {
        if let Some(token) = cancel {
            token.check()?;
        }
        validate_remote_url(&current)?;
        let agent = ureq_agent();

        let mut request = agent.get(&current);
        if max_html > 0 {
            request = request.header("accept", "application/pdf, text/html;q=0.9, */*;q=0.1");
        }
        let resp = request.call().map_err(|err| fetch_error(&current, &err))?;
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
        current = next_hop(&current, &mut seen_https, &location)?;
    };

    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        bail!("failed to fetch {}: HTTP {status}", redact_url(&current));
    }

    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let declared = resp
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok());

    let ceiling = max_pdf.max(max_html);
    if let Some(len) = declared
        && len > ceiling
    {
        bail!(
            "{} is {len} bytes, which exceeds the {ceiling}-byte limit",
            redact_url(&current)
        );
    }

    let mut reader = resp
        .body_mut()
        .with_config()
        .limit(ceiling.saturating_add(1))
        .reader();
    let mut head = vec![0u8; 1024];
    let mut head_len = 0usize;
    while head_len < head.len() {
        if let Some(token) = cancel {
            token.check()?;
        }
        let n = reader
            .read(&mut head[head_len..])
            .map_err(|err| fetch_error(&current, &err))?;
        if n == 0 {
            break;
        }
        head_len += n;
    }
    let head = &head[..head_len];

    if is_html_response(head, content_type.as_deref()) {
        if max_html == 0 {
            bail!("returned an HTML page, not a PDF (login wall or landing page?)");
        }
        if let Some(len) = declared
            && len > max_html
        {
            bail!(
                "HTML is {len} bytes, which exceeds the {max_html}-byte limit for {}",
                redact_url(&current)
            );
        }
        let mut body = Vec::with_capacity(head_len.min(max_html.min(1 << 20) as usize));
        body.extend_from_slice(head);
        if body.len() as u64 > max_html {
            bail!(
                "HTML exceeds the {max_html}-byte limit for {}",
                redact_url(&current)
            );
        }
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            if let Some(token) = cancel {
                token.check()?;
            }
            let n = reader
                .read(&mut buf)
                .map_err(|err| fetch_error(&current, &err))?;
            if n == 0 {
                break;
            }
            if body.len() as u64 + n as u64 > max_html {
                bail!(
                    "HTML exceeds the {max_html}-byte limit for {}",
                    redact_url(&current)
                );
            }
            body.extend_from_slice(&buf[..n]);
        }
        return Ok(Fetched::Html {
            body,
            final_url: current,
            content_type,
        });
    }

    check_pdf_magic(head)
        .with_context(|| format!("{} does not look like a PDF", redact_url(&current)))?;

    if let Some(parent) = pdf_dest.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    let (mut out, tmp) = create_private_tmp(pdf_dest)?;

    let result = (|| -> Result<()> {
        out.write_all(head)?;
        let mut total = head_len as u64;
        if total > max_pdf {
            bail!("{} exceeds the {max_pdf}-byte limit", redact_url(&current));
        }
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            if let Some(token) = cancel {
                token.check()?;
            }
            let n = reader
                .read(&mut buf)
                .map_err(|err| fetch_error(&current, &err))?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > max_pdf {
                bail!("{} exceeds the {max_pdf}-byte limit", redact_url(&current));
            }
            out.write_all(&buf[..n])?;
        }
        out.sync_all()?;
        fs::rename(&tmp, pdf_dest)
            .with_context(|| format!("failed to move download into {}", pdf_dest.display()))?;
        Ok(())
    })();

    if let Err(err) = result {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(Fetched::Pdf)
}

fn ureq_image_agent(timeout: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .max_redirects(0)
        .https_only(false)
        .timeout_connect(Some(timeout.min(Duration::from_secs(5))))
        .timeout_global(Some(timeout))
        .user_agent(concat!("hoja/", env!("CARGO_PKG_VERSION")))
        .http_status_as_error(false)
        .build();
    ureq::Agent::new_with_config(config)
}

/// Fetches a small remote resource (an article image) fully into memory.
///
/// Same rules as [`fetch_remote`]: userinfo and malformed hosts are refused,
/// redirects are followed by hand with no HTTPS->HTTP downgrade, and the body
/// is capped while streaming so a hostile CDN cannot exhaust memory.
pub fn fetch_remote_bytes(
    url: &str,
    max_bytes: u64,
    timeout: Duration,
    cancel: Option<&CancelToken>,
) -> Result<Vec<u8>> {
    if let Some(token) = cancel {
        token.check()?;
    }
    validate_remote_url(url)?;

    let mut current = url.trim().to_string();
    let mut seen_https = current.to_ascii_lowercase().starts_with("https://");
    let mut hops = 0usize;

    let mut resp = loop {
        if let Some(token) = cancel {
            token.check()?;
        }
        validate_remote_url(&current)?;
        let agent = ureq_image_agent(timeout);
        let resp = agent
            .get(&current)
            .header(
                "accept",
                "image/png, image/jpeg, image/gif, image/webp;q=0.9, image/*;q=0.5, */*;q=0.1",
            )
            .call()
            .map_err(|err| fetch_error(&current, &err))?;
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
        current = next_hop(&current, &mut seen_https, &location)?;
    };

    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        bail!("failed to fetch {}: HTTP {status}", redact_url(&current));
    }

    let declared = resp
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok());
    if let Some(len) = declared
        && len > max_bytes
    {
        bail!(
            "{} is {len} bytes, which exceeds the {max_bytes}-byte limit",
            redact_url(&current)
        );
    }

    let mut reader = resp
        .body_mut()
        .with_config()
        .limit(max_bytes.saturating_add(1))
        .reader();
    let mut body = Vec::with_capacity(declared.unwrap_or(0).min(max_bytes).min(1 << 20) as usize);
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        if let Some(token) = cancel {
            token.check()?;
        }
        let n = reader
            .read(&mut buf)
            .map_err(|err| fetch_error(&current, &err))?;
        if n == 0 {
            break;
        }
        if body.len() as u64 + n as u64 > max_bytes {
            bail!(
                "{} exceeds the {max_bytes}-byte limit",
                redact_url(&current)
            );
        }
        body.extend_from_slice(&buf[..n]);
    }
    Ok(body)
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

fn progress(message: &str, opts: &ResolveOptions<'_>) {
    if opts.quiet {
        return;
    }
    eprint!("{message}");
    let _ = io::stderr().flush();
}

fn progress_ok(opts: &ResolveOptions<'_>) {
    if !opts.quiet {
        eprintln!("ok");
    }
}

fn fetch_if_needed(
    url: &str,
    cached: &Path,
    max_html: u64,
    opts: &ResolveOptions<'_>,
) -> Result<Fetched> {
    if let Some(token) = opts.cancel {
        token.check()?;
    }
    if cached_pdf_is_valid(cached) {
        return Ok(Fetched::Pdf);
    }
    progress(&format!("fetching {} ... ", redact_url(url)), opts);
    match fetch_remote(url, cached, MAX_PDF_BYTES, max_html, opts.cancel)? {
        Fetched::Pdf => {
            progress_ok(opts);
            Ok(Fetched::Pdf)
        }
        fetched @ Fetched::Html { .. } => Ok(fetched),
    }
}

pub fn resolve_source(input: &str) -> Result<ResolvedSource> {
    resolve_source_with(input, &ResolveOptions::cli())
}

pub fn resolve_source_with(input: &str, opts: &ResolveOptions<'_>) -> Result<ResolvedSource> {
    if let Some(token) = opts.cancel {
        token.check()?;
    }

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
                progress(
                    &format!("compiling {display_title} with tectonic ... "),
                    opts,
                );
                let pdf = compile_tex_with_cancel(&canonical, opts.cancel)?;
                progress_ok(opts);
                Ok(ResolvedSource {
                    pdf_path: pdf,
                    watch_path: Some(canonical),
                    kind: SourceKind::Tex,
                    display_title,
                    state_key,
                })
            }
            "md" | "markdown" => {
                progress(&format!("compiling {display_title} with typst ... "), opts);
                let pdf = compile_markdown_with_cancel(&canonical, opts.cancel)?;
                progress_ok(opts);
                Ok(ResolvedSource {
                    pdf_path: pdf,
                    watch_path: Some(canonical),
                    kind: SourceKind::Markdown,
                    display_title,
                    state_key,
                })
            }
            "typ" => {
                progress(&format!("compiling {display_title} with typst ... "), opts);
                let pdf = compile_typst_with_cancel(&canonical, opts.cancel)?;
                progress_ok(opts);
                Ok(ResolvedSource {
                    pdf_path: pdf,
                    watch_path: Some(canonical),
                    kind: SourceKind::Typst,
                    display_title,
                    state_key,
                })
            }
            "mmd" | "mermaid" => {
                progress(
                    &format!("rendering {display_title} (mermaid) with typst ... "),
                    opts,
                );
                let pdf = compile_mermaid_with_cancel(&canonical, opts.cancel)?;
                progress_ok(opts);
                Ok(ResolvedSource {
                    pdf_path: pdf,
                    watch_path: Some(canonical),
                    kind: SourceKind::Mermaid,
                    display_title,
                    state_key,
                })
            }
            "dot" | "gv" => {
                progress(
                    &format!("rendering {display_title} (graphviz) with typst ... "),
                    opts,
                );
                let pdf = compile_dot_with_cancel(&canonical, opts.cancel)?;
                progress_ok(opts);
                Ok(ResolvedSource {
                    pdf_path: pdf,
                    watch_path: Some(canonical),
                    kind: SourceKind::Dot,
                    display_title,
                    state_key,
                })
            }
            "epub" => {
                progress(&format!("converting {display_title} to PDF ... "), opts);
                let outcome = web_article::epub_to_pdf(&canonical, opts.cancel)?;
                progress_ok(opts);
                Ok(ResolvedSource {
                    pdf_path: outcome.pdf_path,
                    watch_path: None,
                    kind: SourceKind::Pdf,
                    display_title: outcome.title,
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
        fetch_if_needed(&url, &cached, 0, opts)?;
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
        let dest = dir.join(format!("{}.pdf", url_cache_key(trimmed)));
        let url_title = url_display_title(trimmed);

        if cached_pdf_is_valid(&dest) {
            let display_title = web_article::cached_article_title(&dest).unwrap_or(url_title);
            return Ok(ResolvedSource {
                pdf_path: dest,
                watch_path: None,
                kind: SourceKind::Pdf,
                display_title,
                state_key: format!("url:{without_fragment}"),
            });
        }

        return match fetch_if_needed(&without_fragment, &dest, MAX_HTML_BYTES, opts)? {
            Fetched::Pdf => Ok(ResolvedSource {
                pdf_path: dest,
                watch_path: None,
                kind: SourceKind::Pdf,
                display_title: url_title,
                state_key: format!("url:{without_fragment}"),
            }),
            Fetched::Html {
                body,
                final_url,
                content_type,
            } => {
                progress(
                    &format!("converting {} to PDF ... ", redact_url(&final_url)),
                    opts,
                );
                let outcome = web_article::article_from_html(
                    &final_url,
                    &body,
                    content_type.as_deref(),
                    &dest,
                    opts.cancel,
                )?;
                progress_ok(opts);
                Ok(ResolvedSource {
                    pdf_path: outcome.pdf_path,
                    watch_path: None,
                    kind: SourceKind::Pdf,
                    display_title: outcome.title,
                    state_key: format!("url:{without_fragment}"),
                })
            }
        };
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
    fn resolves_host_only_and_query_redirects() {
        assert_eq!(
            resolve_location("https://example.com", "paper.pdf").unwrap(),
            "https://example.com/paper.pdf"
        );
        assert_eq!(
            resolve_location("https://example.com", "?v=2").unwrap(),
            "https://example.com/?v=2"
        );
        assert_eq!(
            resolve_location("https://example.com/dl?a=1", "?b=2").unwrap(),
            "https://example.com/dl?b=2"
        );
        assert_eq!(
            resolve_location("https://example.com/a/b/c.pdf", "../b.pdf").unwrap(),
            "https://example.com/a/b.pdf"
        );

        let mut seen_https = true;
        assert_eq!(
            next_hop("https://example.com", &mut seen_https, "paper.pdf").unwrap(),
            "https://example.com/paper.pdf"
        );
        assert!(seen_https);
    }

    #[test]
    fn resolves_fragments_scheme_relative_and_rejects_junk() {
        assert_eq!(
            resolve_location("https://example.com/dir/paper.pdf#p1", "#p2").unwrap(),
            "https://example.com/dir/paper.pdf#p2"
        );
        assert_eq!(
            resolve_location("https://example.com/dl", "//cdn.example.com/p.pdf").unwrap(),
            "https://cdn.example.com/p.pdf"
        );
        assert_eq!(
            resolve_location("https://example.com/dl?v=1", "p.pdf?x=2#f").unwrap(),
            "https://example.com/p.pdf?x=2#f"
        );
        assert!(resolve_location("https://example.com/dl", "/etc/passwd\nx").is_err());
        assert!(resolve_location("file:///tmp/x", "y.pdf").is_err());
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

    #[test]
    fn fetch_remote_bytes_streams_body_and_enforces_cap() {
        let body = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3];
        let len = body.len();
        let (url, handle) = serve_once(
            "200 OK",
            vec![
                format!("Content-Length: {len}"),
                "Content-Type: image/png".into(),
            ],
            body.clone(),
        );
        let got = fetch_remote_bytes(&url, 1024, Duration::from_secs(5), None).expect("image");
        let _ = handle.join();
        assert_eq!(got, body);

        let (url, handle) = serve_once(
            "200 OK",
            vec![
                format!("Content-Length: {len}"),
                "Content-Type: image/png".into(),
            ],
            body.clone(),
        );
        let err = fetch_remote_bytes(&url, 4, Duration::from_secs(5), None)
            .expect_err("content-length cap");
        let _ = handle.join();
        assert!(err.to_string().contains("exceeds"), "{err}");
    }

    #[test]
    fn fetch_remote_bytes_refuses_bad_urls_and_pre_cancelled_tokens() {
        for url in [
            "file:///etc/passwd",
            "http://user:pw@127.0.0.1/x.png",
            "not-a-url",
        ] {
            let err = fetch_remote_bytes(url, 64, Duration::from_millis(50), None)
                .expect_err("refused url");
            assert!(!err.to_string().contains("pw@"), "{err}");
        }
        let token = CancelToken::new();
        token.cancel();
        let err = fetch_remote_bytes(
            "http://127.0.0.1:1/x.png",
            64,
            Duration::from_secs(5),
            Some(&token),
        )
        .expect_err("cancelled");
        assert!(err.to_string().contains("cancelled"), "{err}");
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hoja-src-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    fn typst_available() -> bool {
        std::process::Command::new("typst")
            .arg("--version")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok()
    }

    const ARTICLE_PARAGRAPH: &str = "Deep work is the ability to focus without distraction on a cognitively demanding task. It lets you master complicated information faster and produces results that are hard to replicate.";

    fn html_article(title: &str) -> Vec<u8> {
        format!(
            "<!DOCTYPE html><html><head><title>{title}</title></head><body><article><h1>{title}</h1><p>{ARTICLE_PARAGRAPH}</p><p>{ARTICLE_PARAGRAPH}</p></article></body></html>"
        )
        .into_bytes()
    }

    #[test]
    fn fetch_remote_returns_html_when_allowed() {
        let body = html_article("Deep Work");
        let len = body.len();
        let (url, handle) = serve_once(
            "200 OK",
            vec![
                format!("Content-Length: {len}"),
                "Content-Type: text/html; charset=utf-8".into(),
            ],
            body.clone(),
        );
        let dir = temp_dir("fetch-html");
        let dest = dir.join("article.pdf");
        let fetched = fetch_remote(&url, &dest, MAX_PDF_BYTES, MAX_HTML_BYTES, None)
            .expect("html fetch succeeds");
        handle.join().expect("server");

        match fetched {
            Fetched::Html {
                body: got,
                final_url,
                content_type,
            } => {
                assert_eq!(got, body);
                assert_eq!(final_url, url);
                let content_type = content_type.expect("content type");
                assert!(content_type.starts_with("text/html"), "{content_type}");
            }
            Fetched::Pdf => panic!("expected an HTML body"),
        }
        assert!(!dest.exists(), "html fetch must not write a pdf");
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(|entry| entry.ok())
            .collect();
        assert!(leftovers.is_empty(), "temp files left: {leftovers:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fetch_remote_returns_html_without_content_type() {
        let body = html_article("Sniffed");
        let (url, handle) = serve_once("200 OK", Vec::new(), body.clone());
        let dir = temp_dir("fetch-sniff");
        let dest = dir.join("article.pdf");
        let fetched =
            fetch_remote(&url, &dest, MAX_PDF_BYTES, MAX_HTML_BYTES, None).expect("sniffed html");
        handle.join().expect("server");
        match fetched {
            Fetched::Html {
                body: got,
                content_type,
                ..
            } => {
                assert_eq!(got, body);
                assert!(content_type.is_none());
            }
            Fetched::Pdf => panic!("expected sniffed html"),
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fetch_remote_rejects_oversized_html_without_content_length() {
        let mut body = html_article("Too Big");
        body.extend(std::iter::repeat_n(b'x', 8192));
        let (url, handle) = serve_once("200 OK", vec!["Content-Type: text/html".into()], body);
        let dir = temp_dir("fetch-html-cap");
        let dest = dir.join("article.pdf");
        let err =
            fetch_remote(&url, &dest, MAX_PDF_BYTES, 2048, None).expect_err("html cap enforced");
        handle.join().expect("server");
        assert!(format!("{err:#}").contains("exceeds"), "{err:#}");
        assert!(!dest.exists());
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(|entry| entry.ok())
            .collect();
        assert!(leftovers.is_empty(), "temp files left: {leftovers:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fetch_remote_rejects_oversized_html_with_content_length() {
        let mut body = html_article("Too Big");
        body.extend(std::iter::repeat_n(b'x', 8192));
        let len = body.len();
        let (url, handle) = serve_once(
            "200 OK",
            vec![
                format!("Content-Length: {len}"),
                "Content-Type: application/xhtml+xml".into(),
            ],
            body,
        );
        let dir = temp_dir("fetch-html-clen");
        let dest = dir.join("article.pdf");
        let err = fetch_remote(&url, &dest, MAX_PDF_BYTES, 2048, None)
            .expect_err("html content-length cap enforced");
        drop(handle);
        assert!(format!("{err:#}").contains("exceeds"), "{err:#}");
        assert!(!dest.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fetch_remote_follows_redirect_into_html() {
        let body = html_article("Redirected");
        let len = body.len();
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handle = thread::spawn(move || {
            for hop in 0..2 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let response = if hop == 0 {
                    "HTTP/1.1 302 Found\r\nConnection: close\r\nLocation: /article\r\nContent-Length: 0\r\n\r\n".to_string()
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/html\r\nContent-Length: {len}\r\n\r\n"
                    )
                };
                let _ = stream.write_all(response.as_bytes());
                if hop == 1 {
                    let _ = stream.write_all(&body);
                }
                let _ = stream.flush();
            }
        });
        let url = format!("http://{addr}/start");
        let dir = temp_dir("fetch-redirect-html");
        let dest = dir.join("article.pdf");
        let fetched = fetch_remote(&url, &dest, MAX_PDF_BYTES, MAX_HTML_BYTES, None)
            .expect("redirect into html");
        handle.join().expect("server");
        match fetched {
            Fetched::Html { final_url, .. } => {
                assert_eq!(final_url, format!("http://{addr}/article"));
            }
            Fetched::Pdf => panic!("expected html after redirect"),
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn html_branch_refuses_https_downgrade() {
        let mut seen_https = true;
        let err = next_hop(
            "https://example.com/article",
            &mut seen_https,
            "http://example.com/article",
        )
        .expect_err("downgrade refused");
        assert!(err.to_string().contains("downgrade"), "{err}");

        let mut seen_https = false;
        let hop = next_hop(
            "http://example.com/article",
            &mut seen_https,
            "https://example.com/article",
        )
        .expect("upgrade allowed");
        assert_eq!(hop, "https://example.com/article");
        assert!(seen_https);
    }

    #[test]
    fn fetch_remote_aborts_when_already_cancelled() {
        let dir = temp_dir("fetch-cancel");
        let dest = dir.join("article.pdf");
        let token = CancelToken::new();
        token.cancel();
        let err = fetch_remote(
            "http://127.0.0.1:1/article",
            &dest,
            MAX_PDF_BYTES,
            MAX_HTML_BYTES,
            Some(&token),
        )
        .expect_err("cancelled");
        assert!(err.to_string().contains("cancelled"), "{err}");
        assert!(!dest.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_source_with_converts_html_article_and_reuses_cache() {
        if !typst_available() {
            return;
        }
        let body = html_article("Deep Work Notes");
        let len = body.len();
        let (url, handle) = serve_once(
            "200 OK",
            vec![
                format!("Content-Length: {len}"),
                "Content-Type: text/html; charset=utf-8".into(),
            ],
            body,
        );
        let token = CancelToken::new();
        let opts = ResolveOptions::tui(&token);
        let resolved = resolve_source_with(&url, &opts).expect("resolve html article");
        handle.join().expect("server");

        assert_eq!(resolved.kind, SourceKind::Pdf);
        assert!(resolved.watch_path.is_none());
        assert_eq!(resolved.display_title, "Deep Work Notes");
        assert!(resolved.state_key.starts_with("url:http://127.0.0.1"));
        let bytes = fs::read(&resolved.pdf_path).expect("read pdf");
        assert!(bytes.starts_with(b"%PDF-"), "not a pdf");

        let meta = resolved.pdf_path.with_extension("meta.json");
        let sidecar = fs::read_to_string(&meta).expect("sidecar");
        assert!(sidecar.contains("Deep Work Notes"), "{sidecar}");

        let again = resolve_source_with(&url, &opts).expect("cached article");
        assert_eq!(again.pdf_path, resolved.pdf_path);
        assert_eq!(again.display_title, "Deep Work Notes");

        let _ = fs::remove_file(&meta);
        let _ = fs::remove_file(&resolved.pdf_path);
    }

    #[test]
    fn resolve_source_with_dispatches_typst_files() {
        if !typst_available() {
            return;
        }
        let dir = temp_dir("typst-dispatch");
        let source = dir.join("document.typ");
        fs::write(
            &source,
            "#set page(width: 300pt, height: auto)\nHello from hoja.\n",
        )
        .expect("write typst");
        let canonical = fs::canonicalize(&source).expect("canonical");
        let token = CancelToken::new();
        let resolved = resolve_source_with(
            canonical.to_str().expect("utf8 path"),
            &ResolveOptions::tui(&token),
        )
        .expect("resolve typst");
        assert_eq!(resolved.kind, SourceKind::Typst);
        assert_eq!(resolved.watch_path.as_deref(), Some(canonical.as_path()));
        assert_eq!(resolved.display_title, "document.typ");
        let bytes = fs::read(&resolved.pdf_path).expect("read pdf");
        assert!(bytes.starts_with(b"%PDF-"), "not a pdf");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_source_with_dispatches_epub_files() {
        if !typst_available() {
            return;
        }
        let dir = temp_dir("epub-dispatch");
        let book = dir.join("book.epub");
        let chapter = "<html><body><h1>One</h1><p>Hoja turns epub chapters into a cached pdf for the terminal reader.</p></body></html>";
        fs::write(
            &book,
            crate::web_article::synthetic_epub_bytes("Terminal Book", &[chapter]),
        )
        .expect("write epub");
        let canonical = fs::canonicalize(&book).expect("canonical");
        let token = CancelToken::new();
        let resolved = resolve_source_with(
            canonical.to_str().expect("utf8 path"),
            &ResolveOptions::tui(&token),
        )
        .expect("resolve epub");
        assert_eq!(resolved.kind, SourceKind::Pdf);
        assert!(resolved.watch_path.is_none());
        assert_eq!(resolved.display_title, "Terminal Book");
        assert_eq!(resolved.state_key, canonical.to_string_lossy());
        let bytes = fs::read(&resolved.pdf_path).expect("read pdf");
        assert!(bytes.starts_with(b"%PDF-"), "not a pdf");
        let _ = fs::remove_file(resolved.pdf_path.with_extension("meta.json"));
        let _ = fs::remove_file(&resolved.pdf_path);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_location_preserves_empty_interior_segments() {
        assert_eq!(
            resolve_location("https://example.com/dir/page", "a//b").expect("resolve"),
            "https://example.com/dir/a//b"
        );
    }

    #[test]
    fn resolve_source_with_dispatches_mermaid_and_dot_files() {
        if !typst_available() {
            return;
        }
        let dir = temp_dir("diagram-dispatch");
        let mmd = dir.join("events.mmd");
        fs::write(&mmd, "flowchart LR\n  A[Start] --> B[End]\n").expect("write mmd");
        let mmd_canon = fs::canonicalize(&mmd).expect("canonical mmd");
        let token = CancelToken::new();
        let resolved_mmd = resolve_source_with(
            mmd_canon.to_str().expect("utf8 path"),
            &ResolveOptions::tui(&token),
        )
        .expect("resolve mermaid");
        assert_eq!(resolved_mmd.kind, SourceKind::Mermaid);
        assert_eq!(resolved_mmd.watch_path.as_deref(), Some(mmd_canon.as_path()));
        assert_eq!(resolved_mmd.display_title, "events.mmd");
        assert!(fs::read(&resolved_mmd.pdf_path).unwrap().starts_with(b"%PDF-"));

        let dot = dir.join("flow.dot");
        fs::write(&dot, "digraph G { A -> B; }\n").expect("write dot");
        let dot_canon = fs::canonicalize(&dot).expect("canonical dot");
        let resolved_dot = resolve_source_with(
            dot_canon.to_str().expect("utf8 path"),
            &ResolveOptions::tui(&token),
        )
        .expect("resolve dot");
        assert_eq!(resolved_dot.kind, SourceKind::Dot);
        assert_eq!(resolved_dot.watch_path.as_deref(), Some(dot_canon.as_path()));
        assert_eq!(resolved_dot.display_title, "flow.dot");
        assert!(fs::read(&resolved_dot.pdf_path).unwrap().starts_with(b"%PDF-"));

        let _ = fs::remove_dir_all(&dir);
    }
}
