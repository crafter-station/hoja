use crate::doc::LinkTarget;
use crate::layout::NormRect;
use crate::modes::HighlightColor;
use crate::theme::Rgb;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkClass {
    Internal,
    InHoja,
    External,
}

impl LinkClass {
    pub fn rgb(self) -> Rgb {
        match self {
            Self::Internal => HighlightColor::Sky.rgb(),
            Self::InHoja => HighlightColor::Mint.rgb(),
            Self::External => HighlightColor::Amber.rgb(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum LinkAction {
    Jump { page: usize, norm_y: f32 },
    OpenInHoja { target: String, identity: String },
    External { url: String },
    Copy { text: String },
}

pub const ARTICLE_HOST_DENY: &[&str] = &[
    "github.com",
    "gitlab.com",
    "x.com",
    "twitter.com",
    "youtube.com",
    "youtu.be",
    "linkedin.com",
    "google.com",
    "doi.org",
    "dx.doi.org",
    "scholar.google.com",
    "huggingface.co",
];

const ARXIV_RECENT_CUTOFF: u32 = 1501;
const ARXIV_KEY: [char; 6] = ['a', 'r', 'x', 'i', 'v', ':'];

pub fn classify(target: &LinkTarget, dest_y: Option<f32>) -> Option<(LinkClass, LinkAction)> {
    match target {
        LinkTarget::Blocked(_) => None,
        LinkTarget::Page(page) => Some((
            LinkClass::Internal,
            LinkAction::Jump {
                page: (*page).max(0) as usize,
                norm_y: dest_y.unwrap_or(0.0).clamp(0.0, 1.0),
            },
        )),
        LinkTarget::Mailto(addr) => {
            Some((LinkClass::External, LinkAction::Copy { text: addr.clone() }))
        }
        LinkTarget::Web(url) => {
            if is_document_url(url) || is_article_url(url) {
                let target = crate::source::extract_arxiv_id(url).unwrap_or_else(|| url.clone());
                let identity = predicted_identity(&target)
                    .unwrap_or_else(|| format!("url:{}", strip_fragment(url)));
                Some((
                    LinkClass::InHoja,
                    LinkAction::OpenInHoja { target, identity },
                ))
            } else {
                Some((
                    LinkClass::External,
                    LinkAction::External { url: url.clone() },
                ))
            }
        }
    }
}

pub fn is_document_url(url: &str) -> bool {
    if crate::source::extract_arxiv_id(url).is_some() {
        return true;
    }
    let Some((host, path)) = split_http(url) else {
        return false;
    };
    let path = path.to_ascii_lowercase();
    path.ends_with(".pdf") || (host == "openreview.net" && path.starts_with("/pdf"))
}

pub fn is_article_url(url: &str) -> bool {
    let Some((host, path)) = split_http(url) else {
        return false;
    };
    if host_is_denied(&host) {
        return false;
    }
    let segments: Vec<&str> = path.split('/').filter(|seg| !seg.is_empty()).collect();
    if segments.len() < 2 {
        return false;
    }
    let Some(last) = segments.last() else {
        return false;
    };
    match extension(last) {
        None => true,
        Some(ext) => ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm"),
    }
}

pub fn session_identity(state_key: &str) -> String {
    let Some((scheme, rest)) = state_key.split_once(':') else {
        return state_key.to_string();
    };
    if scheme.eq_ignore_ascii_case("arxiv") {
        return format!("{scheme}:{}", strip_arxiv_version(rest));
    }
    if scheme.eq_ignore_ascii_case("url") {
        return format!("{scheme}:{}", strip_fragment(rest));
    }
    state_key.to_string()
}

pub fn predicted_identity(target: &str) -> Option<String> {
    let trimmed = target.trim();
    if let Some(id) = crate::source::extract_arxiv_id(trimmed) {
        return Some(format!("arxiv:{}", strip_arxiv_version(&id)));
    }
    if strip_scheme(trimmed).is_some() {
        return Some(format!("url:{}", strip_fragment(trimmed)));
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArxivMention {
    pub start: usize,
    pub end: usize,
    pub id: String,
}

pub fn find_arxiv_mentions(chars: &[char]) -> Vec<ArxivMention> {
    let mut out = Vec::new();
    let mut idx = 0usize;
    while idx + ARXIV_KEY.len() <= chars.len() {
        if !chars[idx..idx + ARXIV_KEY.len()]
            .iter()
            .zip(ARXIV_KEY.iter())
            .all(|(found, expected)| found.eq_ignore_ascii_case(expected))
        {
            idx += 1;
            continue;
        }
        if idx > 0 && chars[idx - 1].is_alphanumeric() {
            idx += 1;
            continue;
        }
        let Some((id_start, end)) = parse_arxiv_id_at(chars, idx + ARXIV_KEY.len()) else {
            idx += 1;
            continue;
        };
        out.push(ArxivMention {
            start: idx,
            end,
            id: chars[id_start..end].iter().collect(),
        });
        idx = end;
    }
    out
}

pub fn rect_iou(a: NormRect, b: NormRect) -> f32 {
    let inter_w = (a.x1.min(b.x1) - a.x0.max(b.x0)).max(0.0);
    let inter_h = (a.y1.min(b.y1) - a.y0.max(b.y0)).max(0.0);
    let inter = inter_w * inter_h;
    let area_a = (a.x1 - a.x0).max(0.0) * (a.y1 - a.y0).max(0.0);
    let area_b = (b.x1 - b.x0).max(0.0) * (b.y1 - b.y0).max(0.0);
    let union = area_a + area_b - inter;
    if !union.is_finite() || union <= 0.0 {
        return 0.0;
    }
    (inter / union).clamp(0.0, 1.0)
}

fn parse_arxiv_id_at(chars: &[char], pos: usize) -> Option<(usize, usize)> {
    let mut pos = pos;
    if chars.get(pos).is_some_and(|ch| ch.is_whitespace()) {
        pos += 1;
    }
    let id_start = pos;
    let yymm = read_digits(chars, pos, 4)?;
    if !(1..=12).contains(&(yymm % 100)) {
        return None;
    }
    pos += 4;
    if chars.get(pos).copied() != Some('.') {
        return None;
    }
    pos += 1;
    let digits = if yymm < ARXIV_RECENT_CUTOFF { 4 } else { 5 };
    for _ in 0..digits {
        if !chars.get(pos).is_some_and(|ch| ch.is_ascii_digit()) {
            return None;
        }
        pos += 1;
    }
    if chars
        .get(pos)
        .is_some_and(|ch| ch.eq_ignore_ascii_case(&'v'))
    {
        let mut probe = pos + 1;
        let mut seen = 0usize;
        while seen < 3 && chars.get(probe).is_some_and(|ch| ch.is_ascii_digit()) {
            seen += 1;
            probe += 1;
        }
        if seen > 0 {
            pos = probe;
        }
    }
    if chars.get(pos).is_some_and(|ch| ch.is_ascii_digit()) {
        return None;
    }
    Some((id_start, pos))
}

fn read_digits(chars: &[char], pos: usize, count: usize) -> Option<u32> {
    let mut value = 0u32;
    for offset in 0..count {
        let ch = *chars.get(pos + offset)?;
        if !ch.is_ascii_digit() {
            return None;
        }
        value = value * 10 + ch.to_digit(10)?;
    }
    Some(value)
}

fn host_is_denied(host: &str) -> bool {
    ARTICLE_HOST_DENY
        .iter()
        .any(|denied| host == *denied || host.ends_with(&format!(".{denied}")))
}

fn extension(segment: &str) -> Option<&str> {
    let idx = segment.rfind('.')?;
    if idx == 0 || idx + 1 >= segment.len() {
        return None;
    }
    Some(&segment[idx + 1..])
}

fn strip_scheme(url: &str) -> Option<&str> {
    let trimmed = url.trim();
    for prefix in ["https://", "http://"] {
        if let Some(head) = trimmed.get(..prefix.len())
            && head.eq_ignore_ascii_case(prefix)
        {
            return Some(&trimmed[prefix.len()..]);
        }
    }
    None
}

fn strip_fragment(url: &str) -> &str {
    match url.find('#') {
        Some(idx) => &url[..idx],
        None => url,
    }
}

fn strip_query_and_fragment(url: &str) -> &str {
    let end = url.find(['?', '#']).unwrap_or(url.len());
    &url[..end]
}

fn strip_arxiv_version(id: &str) -> &str {
    if let Some(pos) = id.rfind('v') {
        let (base, ver) = id.split_at(pos);
        let digits = &ver[1..];
        if !base.is_empty()
            && !digits.is_empty()
            && digits.len() <= 3
            && digits.bytes().all(|b| b.is_ascii_digit())
        {
            return base;
        }
    }
    id
}

fn split_http(url: &str) -> Option<(String, &str)> {
    let rest = strip_scheme(url)?;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let host_port = match authority.rfind('@') {
        Some(idx) => &authority[idx + 1..],
        None => authority,
    };
    let host = if host_port.starts_with('[') {
        let end = host_port.find(']')?;
        &host_port[..=end]
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    if host.is_empty() {
        return None;
    }
    let path = strip_query_and_fragment(&rest[authority_end..]);
    Some((host, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> NormRect {
        NormRect { x0, y0, x1, y1 }
    }

    fn mentions(input: &str) -> Vec<(usize, usize, String)> {
        let chars: Vec<char> = input.chars().collect();
        find_arxiv_mentions(&chars)
            .into_iter()
            .map(|m| (m.start, m.end, m.id))
            .collect()
    }

    #[test]
    fn finds_arxiv_mentions() {
        assert_eq!(
            mentions("arXiv:1409.0473v7"),
            vec![(0, 17, "1409.0473v7".to_string())]
        );
        assert_eq!(
            mentions("see arXiv: 1706.03762 for details"),
            vec![(4, 21, "1706.03762".to_string())]
        );
        assert!(mentions("xarXiv:1706.03762").is_empty());
        assert!(mentions("arXiv:1713.00001").is_empty());
        assert!(mentions("arXiv:1601.0001").is_empty());
    }

    #[test]
    fn finds_two_arxiv_mentions_on_one_line() {
        let found = mentions("compare arXiv:1409.0473v7 with arXiv:1706.03762.");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].2, "1409.0473v7");
        assert_eq!(found[1].2, "1706.03762");
        assert_eq!(found[0].0, 8);
        assert_eq!(found[1].0, 31);
    }

    #[test]
    fn rejects_trailing_digit_after_version() {
        assert!(mentions("arXiv:1409.0473v7000").is_empty());
        assert!(mentions("arXiv:1409.04731").is_empty());
    }

    #[test]
    fn classify_covers_every_link_target_kind() {
        assert_eq!(
            classify(&LinkTarget::Page(3), Some(0.5)),
            Some((
                LinkClass::Internal,
                LinkAction::Jump {
                    page: 3,
                    norm_y: 0.5
                }
            ))
        );
        assert_eq!(
            classify(&LinkTarget::Page(-4), None),
            Some((
                LinkClass::Internal,
                LinkAction::Jump {
                    page: 0,
                    norm_y: 0.0
                }
            ))
        );

        assert_eq!(
            classify(
                &LinkTarget::Web("https://arxiv.org/abs/1409.0473v7".into()),
                None
            ),
            Some((
                LinkClass::InHoja,
                LinkAction::OpenInHoja {
                    target: "1409.0473v7".into(),
                    identity: "arxiv:1409.0473".into(),
                }
            ))
        );
        assert_eq!(
            classify(
                &LinkTarget::Web("https://example.com/papers/2401.12345.pdf".into()),
                None
            ),
            Some((
                LinkClass::InHoja,
                LinkAction::OpenInHoja {
                    target: "https://example.com/papers/2401.12345.pdf".into(),
                    identity: "url:https://example.com/papers/2401.12345.pdf".into(),
                }
            ))
        );
        assert_eq!(
            classify(
                &LinkTarget::Web("https://blog.x.dev/2024/post#footnote".into()),
                None
            ),
            Some((
                LinkClass::InHoja,
                LinkAction::OpenInHoja {
                    target: "https://blog.x.dev/2024/post#footnote".into(),
                    identity: "url:https://blog.x.dev/2024/post".into(),
                }
            ))
        );
        assert_eq!(
            classify(&LinkTarget::Web("https://github.com/o/r".into()), None),
            Some((
                LinkClass::External,
                LinkAction::External {
                    url: "https://github.com/o/r".into()
                }
            ))
        );
        assert_eq!(
            classify(&LinkTarget::Mailto("mailto:a@b.dev".into()), None),
            Some((
                LinkClass::External,
                LinkAction::Copy {
                    text: "mailto:a@b.dev".into()
                }
            ))
        );
        assert_eq!(
            classify(&LinkTarget::Blocked("javascript".into()), None),
            None
        );
    }

    #[test]
    fn article_url_rules() {
        assert!(!is_article_url("https://github.com/a/b"));
        assert!(!is_article_url("https://example.com/"));
        assert!(is_article_url("https://blog.x.dev/2024/post"));
        assert!(!is_article_url("https://example.com/a/b.png"));
    }

    #[test]
    fn article_url_hosts_paths_and_extensions() {
        assert!(!is_article_url("https://mobile.twitter.com/a/b"));
        assert!(!is_article_url("https://www.youtube.com/watch/v"));
        assert!(!is_article_url("https://EXAMPLE.com/a/b.zip"));
        assert!(is_article_url("https://example.com/a/post.html"));
        assert!(is_article_url("https://example.com/a/post.HTM"));
        assert!(!is_article_url("https://example.com/a/b.json"));
        assert!(!is_article_url("https://example.com/only"));
        assert!(!is_article_url("ftp://example.com/a/b"));
        assert!(is_article_url("https://example.com/a/b?utm=1#x"));
    }

    #[test]
    fn document_url_rules() {
        assert!(is_document_url("https://arxiv.org/abs/1409.0473"));
        assert!(is_document_url("1706.03762"));
        assert!(is_document_url("https://example.com/paper.PDF?dl=1"));
        assert!(is_document_url("https://openreview.net/pdf?id=abc"));
        assert!(!is_document_url("https://openreview.net/forum?id=abc"));
        assert!(!is_document_url("https://blog.x.dev/2024/post"));
        assert!(!is_document_url("https://github.com/a/b"));
    }

    #[test]
    fn session_identity_strips_version_and_fragment() {
        assert_eq!(session_identity("arxiv:1409.0473v7"), "arxiv:1409.0473");
        assert_eq!(session_identity("arxiv:1706.03762"), "arxiv:1706.03762");
        assert_eq!(session_identity("url:https://a/b#frag"), "url:https://a/b");
        assert_eq!(session_identity("local:/tmp/x.pdf"), "local:/tmp/x.pdf");
        assert_eq!(
            predicted_identity("1409.0473v7"),
            Some("arxiv:1409.0473".into())
        );
        assert_eq!(
            predicted_identity("https://a/b#frag"),
            Some("url:https://a/b".into())
        );
        assert_eq!(predicted_identity("not a url"), None);
    }

    #[test]
    fn rect_iou_bounds() {
        let a = rect(0.1, 0.1, 0.3, 0.3);
        assert_eq!(rect_iou(a, rect(0.6, 0.6, 0.9, 0.9)), 0.0);
        assert_eq!(rect_iou(a, a), 1.0);
        let half = rect_iou(a, rect(0.2, 0.1, 0.3, 0.3));
        assert!((half - 0.5).abs() < 1e-5, "expected 0.5, got {half}");
        let quarter = rect_iou(rect(0.0, 0.0, 0.2, 0.2), rect(0.1, 0.1, 0.3, 0.3));
        assert!((quarter - 1.0 / 7.0).abs() < 1e-5, "got {quarter}");
    }

    #[test]
    fn link_class_colors() {
        assert_eq!(LinkClass::Internal.rgb(), HighlightColor::Sky.rgb());
        assert_eq!(LinkClass::InHoja.rgb(), HighlightColor::Mint.rgb());
        assert_eq!(LinkClass::External.rgb(), HighlightColor::Amber.rgb());
    }
}
