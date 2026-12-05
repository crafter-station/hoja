use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::compile::run_with_timeout;
use crate::paths;
use crate::term_text;

pub const MAX_SCAN_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_DIAGRAM_BYTES: usize = 128 * 1024;
pub const MAX_EXTRACTED_DIAGRAMS: usize = 64;
const CLIPBOARD_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DiagramKind {
    Mermaid,
    Dot,
}

impl DiagramKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mermaid => "mermaid",
            Self::Dot => "dot",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Self::Mermaid => "mmd",
            Self::Dot => "dot",
        }
    }

    pub fn from_lang(lang: &str) -> Option<Self> {
        match lang.trim().to_ascii_lowercase().as_str() {
            "mermaid" | "mmd" => Some(Self::Mermaid),
            "dot" | "graphviz" | "gv" => Some(Self::Dot),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MarkdownDiagrams {
    pub has_mermaid: bool,
    pub has_dot: bool,
}

impl MarkdownDiagrams {
    pub fn any(self) -> bool {
        self.has_mermaid || self.has_dot
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExtractedDiagram {
    pub index: usize,
    pub kind: DiagramKind,
    pub diagram_type: String,
    pub title: String,
    pub subtitle: String,
    pub lines: usize,
    pub hash: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StagedDiagram {
    pub path: PathBuf,
    pub kind: DiagramKind,
    pub diagram_type: String,
    pub title: String,
    pub hash: String,
    pub lines: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FenceOpen {
    marker: char,
    len: usize,
    indent: usize,
    kind: Option<DiagramKind>,
}

fn strip_blockquote_prefix(line: &str) -> &str {
    let mut rest = line;
    loop {
        let trimmed = rest.trim_start_matches(' ');
        if trimmed.len() + 3 < rest.len() {
            break;
        }
        if let Some(after) = trimmed.strip_prefix('>') {
            rest = after.strip_prefix(' ').unwrap_or(after);
        } else {
            break;
        }
    }
    rest
}

fn parse_fence_open(line: &str) -> Option<FenceOpen> {
    let unquoted = strip_blockquote_prefix(line);
    let trimmed = unquoted.trim_start_matches([' ', '\t']);
    let indent = unquoted.len() - trimmed.len();
    let mut chars = trimmed.chars();
    let marker = chars.next()?;
    if marker != '`' && marker != '~' {
        return None;
    }
    let len = trimmed.bytes().take_while(|&b| b == marker as u8).count();
    if len < 3 {
        return None;
    }
    let rest = &trimmed[len..];
    if marker == '`' && rest.contains('`') {
        return None;
    }
    let info = rest
        .trim()
        .split(|c: char| c.is_whitespace() || c == '{' || c == ',')
        .next()
        .unwrap_or("");
    Some(FenceOpen {
        marker,
        len,
        indent,
        kind: DiagramKind::from_lang(info),
    })
}

fn is_fence_close(line: &str, marker: char, min_len: usize) -> bool {
    let unquoted = strip_blockquote_prefix(line);
    let trimmed = unquoted.trim_start_matches([' ', '\t']);
    let len = trimmed.bytes().take_while(|&b| b == marker as u8).count();
    len >= min_len && trimmed[len..].trim().is_empty()
}

pub fn detect_markdown_diagrams(markdown: &str) -> MarkdownDiagrams {
    let mut flags = MarkdownDiagrams::default();
    let mut open: Option<(char, usize)> = None;

    for raw_line in markdown.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some((marker, len)) = open {
            if is_fence_close(line, marker, len) {
                open = None;
            }
            continue;
        }
        if let Some(fence) = parse_fence_open(line) {
            match fence.kind {
                Some(DiagramKind::Mermaid) => flags.has_mermaid = true,
                Some(DiagramKind::Dot) => flags.has_dot = true,
                None => {}
            }
            open = Some((fence.marker, fence.len));
            if flags.has_mermaid && flags.has_dot {
                break;
            }
        }
    }
    flags
}

/// Strips ANSI CSI/OSC/DCS escape sequences and stray carriage returns in O(n) time,
/// always preserving valid UTF-8 character boundaries.
pub fn strip_ansi(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'\r' {
            i += 1;
            continue;
        }
        if bytes[i] == 0x1b {
            match bytes.get(i + 1).copied() {
                Some(b'[') => {
                    i += 2;
                    while i < bytes.len() {
                        let b = bytes[i];
                        if (0x40..=0x7e).contains(&b) {
                            i += 1;
                            break;
                        }
                        if b >= 0x80 {
                            break;
                        }
                        i += 1;
                    }
                    continue;
                }
                Some(b']') => {
                    i += 2;
                    while i < bytes.len() {
                        if bytes[i] == 0x07 {
                            i += 1;
                            break;
                        }
                        if bytes[i] == 0x1b && bytes.get(i + 1) == Some(&b'\\') {
                            i += 2;
                            break;
                        }
                        if let Some(ch) = input[i..].chars().next() {
                            i += ch.len_utf8();
                        } else {
                            break;
                        }
                    }
                    continue;
                }
                Some(b'P' | b'_' | b'^' | b'X') => {
                    i += 2;
                    while i < bytes.len() {
                        if bytes[i] == 0x1b && bytes.get(i + 1) == Some(&b'\\') {
                            i += 2;
                            break;
                        }
                        if let Some(ch) = input[i..].chars().next() {
                            i += ch.len_utf8();
                        } else {
                            break;
                        }
                    }
                    continue;
                }
                Some(b) if (0x20..=0x7e).contains(&b) => {
                    i += 2;
                    continue;
                }
                Some(_) | None => {
                    i += 1;
                    continue;
                }
            }
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn is_sequence_message_line(trimmed: &str) -> bool {
    const ARROWS: &[&str] = &[
        "-->>", "->>", "-->", "->", "--x", "-x", "--)", "-)", "<<-->>", "<<->>",
    ];
    let Some(colon) = trimmed.find(':') else {
        return false;
    };
    let head = trimmed[..colon].trim();
    if ARROWS.iter().any(|arrow| head.contains(arrow)) {
        return true;
    }
    let lower = head.to_ascii_lowercase();
    lower.starts_with("note ")
}

fn has_mermaid_entity_at(s: &str, hash_idx: usize) -> bool {
    let rest = &s[hash_idx + 1..];
    let mut end = rest.len().min(13);
    while end > 0 && !rest.is_char_boundary(end) {
        end -= 1;
    }
    let window = &rest[..end];
    let Some(semi) = window.find(';') else {
        return false;
    };
    if semi == 0 || semi > 12 {
        return false;
    }
    let body = &window[..semi];
    body.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn escape_sequence_hashes(message: &str) -> String {
    if !message.contains('#') {
        return message.to_string();
    }
    let mut out = String::with_capacity(message.len() + 8);
    let mut i = 0;
    while i < message.len() {
        let Some(ch) = message[i..].chars().next() else {
            break;
        };
        if ch == '#' && !has_mermaid_entity_at(message, i) {
            out.push_str("#35;");
        } else {
            out.push(ch);
        }
        i += ch.len_utf8();
    }
    out
}

fn first_mermaid_header(source: &str) -> Option<&str> {
    let mut in_frontmatter = false;
    let mut seen_non_empty = false;

    for raw in source.lines() {
        let trimmed = strip_blockquote_prefix(raw).trim();
        if trimmed.is_empty() {
            continue;
        }
        if !seen_non_empty && trimmed == "---" {
            in_frontmatter = true;
            seen_non_empty = true;
            continue;
        }
        if in_frontmatter {
            if trimmed == "---" {
                in_frontmatter = false;
            }
            continue;
        }
        seen_non_empty = true;
        if trimmed.starts_with("%%") {
            continue;
        }
        return Some(trimmed);
    }
    None
}

/// Normalizes Mermaid source so sequenceDiagram labels with `#` (such as CSS
/// selectors `'#done'` or issue numbers `#2740`) render intact in Merman
/// instead of being parsed as Mermaid character-code directives.
pub fn normalize_mermaid_source(source: &str) -> String {
    let is_sequence = first_mermaid_header(source)
        .is_some_and(|header| header == "sequenceDiagram" || header.starts_with("sequenceDiagram "));
    if !is_sequence {
        return source.to_string();
    }

    let mut out = String::with_capacity(source.len() + 16);
    for (idx, raw_line) in source.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let unquoted = strip_blockquote_prefix(line);
        let prefix_len = line.len() - unquoted.len();
        let trimmed = unquoted.trim();
        if is_sequence_message_line(trimmed)
            && let Some(rel_colon) = unquoted.find(':')
        {
            let colon = prefix_len + rel_colon;
            out.push_str(&line[..=colon]);
            out.push_str(&escape_sequence_hashes(&line[colon + 1..]));
        } else {
            out.push_str(line);
        }
    }
    out
}

/// Applies `normalize_mermaid_source` only inside fenced `mermaid` blocks of a
/// Markdown document, leaving everything else untouched.
pub fn preprocess_markdown_mermaid(markdown: &str) -> String {
    if !detect_markdown_diagrams(markdown).has_mermaid {
        return markdown.to_string();
    }

    let mut out = String::with_capacity(markdown.len() + 32);
    let mut open: Option<FenceOpen> = None;
    let mut block_buf = String::new();

    for segment in markdown.split_inclusive('\n') {
        let line = segment
            .strip_suffix('\n')
            .unwrap_or(segment)
            .strip_suffix('\r')
            .unwrap_or_else(|| segment.strip_suffix('\n').unwrap_or(segment));

        if let Some(fence) = open {
            if is_fence_close(line, fence.marker, fence.len) {
                if fence.kind == Some(DiagramKind::Mermaid) {
                    out.push_str(&normalize_mermaid_source(&block_buf));
                } else {
                    out.push_str(&block_buf);
                }
                block_buf.clear();
                out.push_str(segment);
                open = None;
            } else {
                block_buf.push_str(segment);
            }
            continue;
        }

        if let Some(fence) = parse_fence_open(line) {
            open = Some(fence);
            out.push_str(segment);
        } else {
            out.push_str(segment);
        }
    }

    if !block_buf.is_empty() {
        if open.is_some_and(|f| f.kind == Some(DiagramKind::Mermaid)) {
            out.push_str(&normalize_mermaid_source(&block_buf));
        } else {
            out.push_str(&block_buf);
        }
    }

    out
}

fn is_rule_char(ch: char) -> bool {
    matches!(ch, '─' | '━' | '═' | '┄' | '┅' | '┈' | '┉' | '╌' | '╍')
}

fn is_box_corner(ch: char) -> bool {
    matches!(
        ch,
        '┌' | '┐' | '└' | '┘' | '╭' | '╮' | '╰' | '╯' | '╔' | '╗' | '╚' | '╝' | '├' | '┤'
    )
}

fn is_box_horizontal_rule(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut rule_count = 0usize;
    for ch in trimmed.chars() {
        if is_rule_char(ch) {
            rule_count += 1;
        } else if is_box_corner(ch) || ch.is_whitespace() {
            continue;
        } else {
            return false;
        }
    }
    rule_count >= 8
}

/// Detects terminal code-block headers such as fx's `─ mermaid ──────────` or
/// box-framed `╭─ mermaid ────────╮`.
fn parse_box_fence_open(line: &str) -> Option<DiagramKind> {
    let trimmed = line.trim();
    let rule_count = trimmed.chars().filter(|&c| is_rule_char(c)).count();
    if rule_count < 4 {
        return None;
    }
    let inner = trimmed
        .trim_matches(|c: char| is_rule_char(c) || is_box_corner(c) || c.is_whitespace());
    if inner.is_empty() || inner.len() > 24 || inner.contains(char::is_whitespace) {
        return None;
    }
    DiagramKind::from_lang(inner)
}

fn strip_box_borders_and_dedent(lines: &[&str]) -> String {
    let start = lines
        .iter()
        .position(|l| !l.trim().is_empty())
        .unwrap_or(lines.len());
    let end = lines
        .iter()
        .rposition(|l| !l.trim().is_empty())
        .map(|idx| idx + 1)
        .unwrap_or(start);
    if start >= end {
        return String::new();
    }
    let mut cleaned: Vec<&str> = lines[start..end].to_vec();

    let all_left_bordered = cleaned.iter().all(|l| {
        let t = l.trim_start();
        t.is_empty() || t.starts_with('│') || t.starts_with('┃') || t.starts_with('║')
    });
    if all_left_bordered {
        for line in &mut cleaned {
            let t = line.trim_start();
            if let Some(rest) = t
                .strip_prefix('│')
                .or_else(|| t.strip_prefix('┃'))
                .or_else(|| t.strip_prefix('║'))
            {
                let rest = rest.trim_end();
                let rest = rest
                    .strip_suffix('│')
                    .or_else(|| rest.strip_suffix('┃'))
                    .or_else(|| rest.strip_suffix('║'))
                    .unwrap_or(rest);
                *line = rest.trim_end();
            }
        }
    }

    let min_indent = cleaned
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.bytes().take_while(|b| *b == b' ' || *b == b'\t').count())
        .min()
        .unwrap_or(0);

    let mut out = String::new();
    for (idx, line) in cleaned.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        if line.len() >= min_indent && !line.trim().is_empty() {
            out.push_str(line[min_indent..].trim_end());
        } else {
            out.push_str(line.trim_end());
        }
    }
    out
}

fn parse_mermaid_header_type(trimmed: &str) -> Option<&'static str> {
    if trimmed.is_empty() {
        return None;
    }
    const EXACT_OR_SPACE: &[&str] = &[
        "sequenceDiagram",
        "stateDiagram-v2",
        "stateDiagram",
        "classDiagram-v2",
        "classDiagram",
        "erDiagram",
        "gantt",
        "gitGraph",
        "mindmap",
        "journey",
        "timeline",
        "quadrantChart",
        "requirementDiagram",
        "C4Context",
        "C4Container",
        "C4Component",
        "C4Dynamic",
        "C4Deployment",
        "sankey-beta",
        "xychart-beta",
        "block-beta",
        "packet-beta",
        "architecture-beta",
        "kanban",
        "zenuml",
        "radar-beta",
        "treemap-beta",
    ];
    for &kw in EXACT_OR_SPACE {
        if trimmed == kw
            || trimmed
                .strip_prefix(kw)
                .is_some_and(|rest| rest.starts_with(char::is_whitespace) || rest.starts_with(':'))
        {
            return Some(kw);
        }
    }

    for kw in ["flowchart", "graph"] {
        if let Some(rest) = trimmed.strip_prefix(kw)
            && rest.starts_with(char::is_whitespace)
        {
            let dir = rest.split_whitespace().next().unwrap_or("");
            if matches!(dir, "TD" | "TB" | "BT" | "RL" | "LR") {
                return Some(kw);
            }
        }
    }

    if trimmed == "pie"
        || trimmed
            .strip_prefix("pie")
            .is_some_and(|rest| rest.starts_with(" showData") || rest.starts_with(" title "))
    {
        return Some("pie");
    }

    None
}

fn is_dot_header_kind(trimmed: &str) -> Option<&'static str> {
    let rest = trimmed
        .strip_prefix("strict ")
        .map(str::trim_start)
        .unwrap_or(trimmed);
    if let Some(after) = rest.strip_prefix("digraph")
        && (after.is_empty() || after.starts_with(char::is_whitespace) || after.starts_with('{'))
    {
        return Some("digraph");
    }
    if let Some(after) = rest.strip_prefix("graph")
        && (after.is_empty() || after.starts_with(char::is_whitespace) || after.starts_with('{'))
    {
        return Some("graph");
    }
    None
}

fn looks_like_mermaid_node_decl(trimmed: &str) -> bool {
    let bytes = trimmed.as_bytes();
    let id_len = bytes
        .iter()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(**b, b'_' | b'-'))
        .count();
    if id_len == 0 || id_len >= bytes.len() {
        return false;
    }
    let rest = &trimmed[id_len..];
    (rest.starts_with('[') && rest.ends_with(']'))
        || (rest.starts_with('(') && rest.ends_with(')'))
        || (rest.starts_with('{') && rest.ends_with('}'))
        || (rest.starts_with('>') && rest.ends_with(']'))
}

fn looks_like_prompt_or_heading(trimmed: &str) -> bool {
    trimmed.starts_with("# ")
        || trimmed.starts_with("## ")
        || trimmed.starts_with("### ")
        || trimmed.starts_with("$ ")
        || trimmed.starts_with("❯ ")
        || trimmed.starts_with("• ")
        || is_box_horizontal_rule(trimmed)
        || parse_fence_open(trimmed).is_some()
        || parse_box_fence_open(trimmed).is_some()
}

fn looks_like_mermaid_body_line(line: &str, base_indent: usize) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || looks_like_prompt_or_heading(trimmed) {
        return false;
    }
    let indent = line.bytes().take_while(|b| *b == b' ' || *b == b'\t').count();
    if indent > base_indent {
        return true;
    }

    const KEYWORDS: &[&str] = &[
        "participant ",
        "actor ",
        "create ",
        "destroy ",
        "note ",
        "Note ",
        "loop ",
        "alt ",
        "else",
        "opt ",
        "par ",
        "and ",
        "critical ",
        "option ",
        "break ",
        "rect ",
        "end",
        "activate ",
        "deactivate ",
        "box ",
        "autonumber",
        "title",
        "section ",
        "subgraph ",
        "direction ",
        "style ",
        "classDef ",
        "class ",
        "linkStyle ",
        "click ",
        "state ",
        "accTitle",
        "accDescr",
        "dateFormat ",
        "axisFormat ",
        "excludes ",
        "commit",
        "branch ",
        "checkout ",
        "merge ",
        "cherry-pick ",
        "%%",
    ];
    if KEYWORDS
        .iter()
        .any(|kw| trimmed == *kw || trimmed.starts_with(kw))
    {
        return true;
    }

    const OPERATORS: &[&str] = &[
        "->>", "-->>", "-->", "->", "-.->", "==>", "-x", "--x", "-)", "--)", "<--", "<->", "o--",
        "*--", "--o", "--*", "||--", "}o--", "}|--", "--||", "--o{", "--|{", ":::", "<|--",
        "--|>", "..>", "<..",
    ];
    if OPERATORS.iter().any(|op| trimmed.contains(op)) {
        return true;
    }

    // Pie entry `"Label" : 42`, node declarations (`A[Start]`), or class/ER block braces `{` / `}`
    if trimmed == "}" || trimmed.ends_with('{') || looks_like_mermaid_node_decl(trimmed) {
        return true;
    }
    if trimmed.starts_with('"') && trimmed.contains(':') {
        return true;
    }

    false
}

fn scan_bare_mermaid(lines: &[&str], start: usize) -> Option<(usize, String)> {
    let mut header_idx = start;
    if lines[header_idx].trim().starts_with("%%{") {
        header_idx += 1;
        while header_idx < lines.len() && lines[header_idx].trim().is_empty() {
            header_idx += 1;
        }
        if header_idx >= lines.len() {
            return None;
        }
    }

    let header_line = lines[header_idx];
    let header_trimmed = header_line.trim();
    parse_mermaid_header_type(header_trimmed)?;

    let base_indent = header_line
        .bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count();

    let mut end = header_idx + 1;
    let mut body_lines = 0usize;
    let mut idx = header_idx + 1;

    while idx < lines.len() {
        let line = lines[idx];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            // Allow up to two blank lines if followed by another diagram line.
            let mut look = idx + 1;
            while look < lines.len() && look <= idx + 2 && lines[look].trim().is_empty() {
                look += 1;
            }
            if look < lines.len() && looks_like_mermaid_body_line(lines[look], base_indent) {
                idx += 1;
                continue;
            }
            break;
        }
        if looks_like_mermaid_body_line(line, base_indent) {
            body_lines += 1;
            end = idx + 1;
            idx += 1;
            continue;
        }
        break;
    }

    if body_lines == 0 {
        return None;
    }
    let body = strip_box_borders_and_dedent(&lines[start..end]);
    Some((end, body))
}

fn scan_bare_dot(lines: &[&str], start: usize) -> Option<(usize, String)> {
    let trimmed = lines[start].trim();
    is_dot_header_kind(trimmed)?;
    if !trimmed.contains('{') {
        // Allow opening brace on the next non-empty line (`digraph G\n{ ... }`).
        let mut next = start + 1;
        while next < lines.len() && next <= start + 2 && lines[next].trim().is_empty() {
            next += 1;
        }
        if next >= lines.len() || !lines[next].trim().starts_with('{') {
            return None;
        }
    }

    let mut depth = 0i32;
    let mut seen_open = false;
    let mut in_quotes = false;
    let mut escape = false;
    let mut in_block_comment = false;

    for (offset, line) in lines[start..].iter().enumerate() {
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if in_block_comment {
                if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    in_block_comment = false;
                    i += 2;
                    continue;
                }
                i += 1;
                continue;
            }
            if in_quotes {
                if escape {
                    escape = false;
                } else if bytes[i] == b'\\' {
                    escape = true;
                } else if bytes[i] == b'"' {
                    in_quotes = false;
                }
                i += 1;
                continue;
            }
            if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
                break;
            }
            if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                in_block_comment = true;
                i += 2;
                continue;
            }
            match bytes[i] {
                b'"' => in_quotes = true,
                b'{' => {
                    depth += 1;
                    seen_open = true;
                }
                b'}' => {
                    depth -= 1;
                    if seen_open && depth == 0 {
                        let end = start + offset + 1;
                        let body = strip_box_borders_and_dedent(&lines[start..end]);
                        let inner = body
                            .split_once('{')
                            .and_then(|(_, rest)| rest.rsplit_once('}'))
                            .map(|(mid, _)| mid.trim())
                            .unwrap_or("");
                        if !inner.is_empty() {
                            return Some((end, body));
                        }
                        return None;
                    }
                    if depth < 0 {
                        return None;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        if offset > 512 {
            return None;
        }
    }
    None
}

fn diagram_type_label(kind: DiagramKind, source: &str) -> String {
    match kind {
        DiagramKind::Mermaid => {
            if let Some(header) = first_mermaid_header(source) {
                if let Some(ty) = parse_mermaid_header_type(header) {
                    if matches!(ty, "flowchart" | "graph") {
                        let dir = header.split_whitespace().nth(1).unwrap_or("");
                        if !dir.is_empty() {
                            return format!("{ty} {dir}");
                        }
                    }
                    return ty.to_string();
                }
                let first_tok = header.split_whitespace().next().unwrap_or("mermaid");
                return term_text::sanitize(first_tok, 32);
            }
            "mermaid".to_string()
        }
        DiagramKind::Dot => {
            for line in source.lines() {
                let t = line.trim();
                if let Some(ty) = is_dot_header_kind(t) {
                    return ty.to_string();
                }
            }
            "dot".to_string()
        }
    }
}

fn build_diagram_title(kind: DiagramKind, diagram_type: &str, source: &str) -> String {
    let summary = match kind {
        DiagramKind::Mermaid => {
            let mut explicit_title: Option<String> = None;
            let mut participants: Vec<String> = Vec::new();
            let mut first_edge: Option<String> = None;

            for raw in source.lines() {
                let t = raw.trim();
                if t.is_empty() || t.starts_with("%%") {
                    continue;
                }
                if let Some(rest) = t.strip_prefix("title ") {
                    let clean = rest.trim();
                    if !clean.is_empty() {
                        explicit_title = Some(clean.to_string());
                        break;
                    }
                }
                if let Some(rest) = t
                    .strip_prefix("participant ")
                    .or_else(|| t.strip_prefix("actor "))
                {
                    let name = rest.split(" as ").next().unwrap_or(rest).trim();
                    if !name.is_empty() && participants.len() < 8 {
                        participants.push(name.to_string());
                    }
                    continue;
                }
                if first_edge.is_none()
                    && (t.contains("->") || t.contains("-->") || t.contains("==>"))
                    && !t.starts_with("flowchart")
                    && !t.starts_with("graph")
                {
                    let snippet = t.split(':').next().unwrap_or(t).trim();
                    if !snippet.is_empty() {
                        first_edge = Some(snippet.to_string());
                    }
                }
            }

            if let Some(title) = explicit_title {
                format!("{diagram_type}: {title}")
            } else if participants.len() >= 2 {
                let preview = participants
                    .iter()
                    .take(3)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ");
                if participants.len() > 3 {
                    format!("{diagram_type}: {preview} (+{})", participants.len() - 3)
                } else {
                    format!("{diagram_type}: {preview}")
                }
            } else if let Some(edge) = first_edge {
                format!("{diagram_type}: {edge}")
            } else {
                diagram_type.to_string()
            }
        }
        DiagramKind::Dot => {
            let mut graph_name: Option<String> = None;
            for raw in source.lines() {
                let t = raw.trim();
                if is_dot_header_kind(t).is_some() {
                    let before_brace = t.split('{').next().unwrap_or("").trim();
                    let name = before_brace
                        .split_whitespace()
                        .last()
                        .filter(|tok| !matches!(*tok, "strict" | "digraph" | "graph"))
                        .map(|tok| tok.trim_matches('"'));
                    if let Some(name) = name
                        && !name.is_empty()
                    {
                        graph_name = Some(name.to_string());
                    }
                    break;
                }
            }
            match graph_name {
                Some(name) => format!("{diagram_type} {name}"),
                None => diagram_type.to_string(),
            }
        }
    };
    term_text::sanitize(&summary, 96)
}

fn short_hash(kind: DiagramKind, source: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(kind.as_str().as_bytes());
    hasher.update(b"\0");
    hasher.update(source.as_bytes());
    let full = format!("{:x}", hasher.finalize());
    full[..12].to_string()
}

/// Extracts Mermaid and Graphviz DOT diagrams from terminal output, Markdown,
/// or clipboard text. Returns deduplicated diagrams ordered newest-first.
pub fn extract_diagrams(raw_text: &str) -> Vec<ExtractedDiagram> {
    let bounded = if raw_text.len() > MAX_SCAN_BYTES {
        let mut start = raw_text.len() - MAX_SCAN_BYTES;
        while start < raw_text.len() && !raw_text.is_char_boundary(start) {
            start += 1;
        }
        &raw_text[start..]
    } else {
        raw_text
    };

    let clean = strip_ansi(bounded);
    let lines: Vec<&str> = clean.lines().collect();
    let mut found: Vec<(DiagramKind, String)> = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];

        if let Some(fence) = parse_fence_open(line) {
            let mut end = i + 1;
            while end < lines.len() && !is_fence_close(lines[end], fence.marker, fence.len) {
                end += 1;
            }
            if let Some(kind) = fence.kind {
                let body = strip_box_borders_and_dedent(&lines[i + 1..end]);
                if !body.is_empty() && body.len() <= MAX_DIAGRAM_BYTES {
                    found.push((kind, body));
                }
            }
            i = if end < lines.len() { end + 1 } else { end };
            continue;
        }

        if let Some(kind) = parse_box_fence_open(line) {
            let mut end = i + 1;
            while end < lines.len() && !is_box_horizontal_rule(lines[end]) {
                end += 1;
            }
            let body = strip_box_borders_and_dedent(&lines[i + 1..end]);
            if !body.is_empty() && body.len() <= MAX_DIAGRAM_BYTES {
                found.push((kind, body));
            }
            i = if end < lines.len() { end + 1 } else { end };
            continue;
        }

        if let Some((next_i, body)) = scan_bare_mermaid(&lines, i) {
            if !body.is_empty() && body.len() <= MAX_DIAGRAM_BYTES {
                found.push((DiagramKind::Mermaid, body));
            }
            i = next_i;
            continue;
        }

        if let Some((next_i, body)) = scan_bare_dot(&lines, i) {
            if !body.is_empty() && body.len() <= MAX_DIAGRAM_BYTES {
                found.push((DiagramKind::Dot, body));
            }
            i = next_i;
            continue;
        }

        i += 1;
    }

    // Keep the most recent occurrence of each unique diagram, newest-first.
    let mut seen: HashSet<String> = HashSet::new();
    let mut newest_first: Vec<ExtractedDiagram> = Vec::new();

    for (kind, source) in found.into_iter().rev() {
        let hash = short_hash(kind, &source);
        if !seen.insert(hash.clone()) {
            continue;
        }
        let diagram_type = diagram_type_label(kind, &source);
        let title = build_diagram_title(kind, &diagram_type, &source);
        let line_count = source.lines().count().max(1);
        let subtitle = format!(
            "{} · {} line{}",
            kind.as_str(),
            line_count,
            if line_count == 1 { "" } else { "s" }
        );
        newest_first.push(ExtractedDiagram {
            index: newest_first.len() + 1,
            kind,
            diagram_type,
            title,
            subtitle,
            lines: line_count,
            hash,
            source,
        });
        if newest_first.len() >= MAX_EXTRACTED_DIAGRAMS {
            break;
        }
    }

    newest_first
}

fn diagrams_cache_dir() -> Result<PathBuf> {
    let base = dirs::cache_dir().context("could not determine cache directory")?;
    let dir = base.join("hoja").join("diagrams");
    paths::ensure_private_dir(&dir)?;
    Ok(dir)
}

fn safe_file_slug(text: &str) -> String {
    let mut slug = String::with_capacity(40);
    let mut prev_dash = false;
    for ch in text.chars() {
        let c = ch.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            slug.push(c);
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= 36 {
            break;
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "diagram".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Writes a diagram snippet to a private `0600` content-addressed file under
/// `<cache>/hoja/diagrams/` so `hoja` can compile, cache, and annotate it cleanly.
pub fn stage_diagram(
    kind: DiagramKind,
    raw_source: &str,
    title_override: Option<&str>,
) -> Result<StagedDiagram> {
    let clean = strip_ansi(raw_source);
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        bail!("diagram source is empty");
    }
    if trimmed.len() > MAX_DIAGRAM_BYTES {
        bail!(
            "diagram exceeds {} byte limit ({} bytes)",
            MAX_DIAGRAM_BYTES,
            trimmed.len()
        );
    }

    let diagram_type = diagram_type_label(kind, trimmed);
    let title = match title_override.map(str::trim).filter(|s| !s.is_empty()) {
        Some(custom) => term_text::sanitize(custom, 96),
        None => build_diagram_title(kind, &diagram_type, trimmed),
    };
    let hash = short_hash(kind, trimmed);
    let slug = safe_file_slug(&title);
    let dir = diagrams_cache_dir()?;
    let dest = dir.join(format!("{slug}-{}.{}", &hash[..8], kind.ext()));

    let mut payload = trimmed.to_string();
    payload.push('\n');
    let path = paths::write_private_file(&dest, payload.as_bytes(), true)?;

    Ok(StagedDiagram {
        path,
        kind,
        diagram_type,
        title,
        hash,
        lines: trimmed.lines().count().max(1),
    })
}

pub fn read_clipboard() -> Result<String> {
    #[cfg(target_os = "macos")]
    let candidates: &[(&str, &[&str])] = &[("pbpaste", &[])];
    #[cfg(not(target_os = "macos"))]
    let candidates: &[(&str, &[&str])] = &[
        ("wl-paste", &["--no-newline"]),
        ("xclip", &["-o", "-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--output"]),
    ];

    let mut last_err = None;
    for &(bin, args) in candidates {
        let mut cmd = Command::new(crate::compile::resolve_tool(bin));
        cmd.args(args);
        match run_with_timeout(cmd, CLIPBOARD_TIMEOUT, MAX_SCAN_BYTES, 16 * 1024, None) {
            Ok(out) if out.status.success() => {
                return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
            }
            Ok(out) => {
                last_err = Some(format!(
                    "{bin} exited with {}: {}",
                    out.status,
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
            Err(err) => {
                last_err = Some(format!("{bin}: {err:#}"));
            }
        }
    }
    bail!(
        "could not read clipboard ({})",
        last_err.unwrap_or_else(|| "no clipboard tool found".to_string())
    )
}

/// Checks if a map of cached hashes already has a match (used by tests/helpers).
#[allow(dead_code)]
pub fn dedup_by_hash(items: Vec<ExtractedDiagram>) -> Vec<ExtractedDiagram> {
    let mut map: HashMap<String, ExtractedDiagram> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for item in items {
        if !map.contains_key(&item.hash) {
            order.push(item.hash.clone());
            map.insert(item.hash.clone(), item);
        }
    }
    order
        .into_iter()
        .enumerate()
        .filter_map(|(i, h)| {
            map.remove(&h).map(|mut d| {
                d.index = i + 1;
                d
            })
        })
        .collect()
}

pub fn prune_old_staged_diagrams(max_keep: usize) {
    let Ok(dir) = diagrams_cache_dir() else {
        return;
    };
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let meta = entry.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            Some((modified, path))
        })
        .collect();
    if files.len() <= max_keep {
        return;
    }
    files.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    for (_, stale) in files.into_iter().skip(max_keep) {
        let _ = fs::remove_file(stale);
    }
    crate::compile::prune_diagram_cache(max_keep);
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAHFIR_FX_OUTPUT: &str = r#"Short answer

Your events branch is a browser daemon event bus, not an MCP events implementation.

How the events branch actually works

─ mermaid ────────────────────────────────────────────────────────────────────
sequenceDiagram
    participant Agent
    participant CLI_MCP as CLI or MCP tools
    participant Daemon as daemon/actions + Bus
    participant CDP as Chrome/CDP
    participant Page as Isolated-world observer

    Agent->>CLI_MCP: events start --selector '#done' --state visible --once
    CLI_MCP->>Daemon: events_start (session, owner, policy)
    Daemon->>Daemon: policy gate + idempotency + capacity
    Daemon->>CDP: Runtime.addBinding + Page.addScriptToEvaluateOnNewDocument
    CDP->>Page: event-observer.js in isolated world
    Page->>CDP: bindingCalled(nonce, state, label)
    CDP->>Daemon: raw CDP event
    Daemon->>Daemon: classify -> buffer -> subscription.ready
    Daemon-->>Agent: id + cursor + alreadySatisfied

    Agent->>CLI_MCP: click / navigate / other action
    Page->>CDP: bindingCalled change or navigation event
    CDP->>Daemon: raw event -> shared source -> sub buffer
    Agent->>CLI_MCP: events read/wait id --since cursor
    CLI_MCP->>Daemon: events_read (outside DaemonState lock)
    Daemon-->>Agent: events + new cursor + head + consumed
──────────────────────────────────────────────────────────────────────────────

The key design points in laf/events-final are:
- Bus: owns subscriptions and shared sources
"#;

    #[test]
    fn extracts_fx_box_ruled_mermaid_sequence_diagram() {
        let diagrams = extract_diagrams(LAHFIR_FX_OUTPUT);
        assert_eq!(diagrams.len(), 1);
        let d = &diagrams[0];
        assert_eq!(d.index, 1);
        assert_eq!(d.kind, DiagramKind::Mermaid);
        assert_eq!(d.diagram_type, "sequenceDiagram");
        assert!(d.title.contains("sequenceDiagram"));
        assert!(d.title.contains("Agent"));
        assert!(d.source.starts_with("sequenceDiagram\n"));
        assert!(d.source.contains("events start --selector '#done'"));
        assert!(d.source.ends_with("consumed"));
        assert!(!d.source.contains("The key design points"));
    }

    #[test]
    fn extracts_unfenced_sequence_diagram_and_stops_before_prose() {
        let raw = r#"How the events branch actually works

sequenceDiagram
    participant Agent
    participant CLI_MCP as CLI or MCP tools

    Agent->>CLI_MCP: events start --selector '#done'
    CLI_MCP-->>Agent: id + cursor

    Agent->>CLI_MCP: click / navigate
    CLI_MCP-->>Agent: events + head

The key design points in laf/events-final are:
- Bus: owns subscriptions
"#;
        let diagrams = extract_diagrams(raw);
        assert_eq!(diagrams.len(), 1);
        assert_eq!(diagrams[0].kind, DiagramKind::Mermaid);
        assert!(diagrams[0].source.contains("click / navigate"));
        assert!(!diagrams[0].source.contains("The key design points"));
    }

    #[test]
    fn extracts_markdown_fences_and_orders_newest_first_with_dedup() {
        let md = r#"
First attempt:

```mermaid
flowchart LR
  A[One] --> B[Two]
```

Graphviz:

```dot
digraph Flow {
  A -> B;
}
```

Repeated flowchart:

```mermaid
flowchart LR
  A[One] --> B[Two]
```
"#;
        let diagrams = extract_diagrams(md);
        assert_eq!(diagrams.len(), 2);
        assert_eq!(diagrams[0].index, 1);
        assert_eq!(diagrams[0].kind, DiagramKind::Mermaid);
        assert_eq!(diagrams[0].diagram_type, "flowchart LR");
        assert_eq!(diagrams[1].index, 2);
        assert_eq!(diagrams[1].kind, DiagramKind::Dot);
        assert_eq!(diagrams[1].diagram_type, "digraph");
        assert_eq!(diagrams[1].title, "digraph Flow");
    }

    #[test]
    fn extracts_box_bordered_mermaid_and_strips_ansi() {
        let raw = "\x1b[90m╭─ mermaid ──────────╮\x1b[0m\n\
                   \x1b[90m│\x1b[0m \x1b[36mstateDiagram-v2\x1b[0m    \x1b[90m│\x1b[0m\n\
                   \x1b[90m│\x1b[0m     [*] --> Idle   \x1b[90m│\x1b[0m\n\
                   \x1b[90m│\x1b[0m     Idle --> Busy  \x1b[90m│\x1b[0m\n\
                   \x1b[90m╰────────────────────╯\x1b[0m\n";
        let diagrams = extract_diagrams(raw);
        assert_eq!(diagrams.len(), 1);
        assert_eq!(diagrams[0].diagram_type, "stateDiagram-v2");
        assert_eq!(diagrams[0].source, "stateDiagram-v2\n    [*] --> Idle\n    Idle --> Busy");
    }

    #[test]
    fn extracts_bare_graphviz_with_quoted_braces_and_comments() {
        let raw = r#"
Here is the graph:
strict digraph "Event Bus" {
  // comment with }
  a [label="node {1}"];
  a -> b;
}
Trailing prose here.
"#;
        let diagrams = extract_diagrams(raw);
        assert_eq!(diagrams.len(), 1);
        assert_eq!(diagrams[0].kind, DiagramKind::Dot);
        assert!(diagrams[0].source.contains(r#"label="node {1}""#));
        assert!(!diagrams[0].source.contains("Trailing prose"));
    }

    #[test]
    fn ignores_non_diagram_code_and_prose() {
        let raw = r#"
```rust
fn main() {
    let graph = "not a diagram";
    println!("sequenceDiagram");
}
```
The graph shows throughput increasing over time.
"#;
        assert!(extract_diagrams(raw).is_empty());
    }

    #[test]
    fn normalizes_bare_hashes_only_in_sequence_diagram_messages() {
        let seq = "sequenceDiagram\n  A->>B: selector '#done' and #2740 and #35;kept and #amp;ok\n  Note right of A: check #done\n";
        let normalized = normalize_mermaid_source(seq);
        assert!(normalized.contains("selector '#35;done'"));
        assert!(normalized.contains("and #35;2740"));
        assert!(normalized.contains("and #35;kept"));
        assert!(normalized.contains("and #amp;ok"));
        assert!(normalized.contains("Note right of A: check #35;done"));

        let flow = "flowchart LR\n  A[Box] --> B[End]\n  style A fill:#eeeeee\n";
        assert_eq!(normalize_mermaid_source(flow), flow);
    }

    #[test]
    fn preprocesses_only_mermaid_fences_in_markdown() {
        let md = "# Title #1\n\n```mermaid\nsequenceDiagram\n  A->>B: click '#done'\n```\n\n```bash\necho '#done'\n```\n";
        let out = preprocess_markdown_mermaid(md);
        assert!(out.contains("# Title #1"));
        assert!(out.contains("A->>B: click '#35;done'"));
        assert!(out.contains("echo '#done'"));
    }

    #[test]
    fn detect_markdown_diagrams_respects_fences_only() {
        let plain = "# Hello\n\nInline `mermaid` and `dot` mention.\n";
        assert_eq!(detect_markdown_diagrams(plain), MarkdownDiagrams::default());

        let both = "```mermaid\ngraph LR\n  A-->B\n```\n\n~~~graphviz\ndigraph { a -> b }\n~~~\n";
        assert_eq!(
            detect_markdown_diagrams(both),
            MarkdownDiagrams {
                has_mermaid: true,
                has_dot: true,
            }
        );

        let nested = "````markdown\n```mermaid\ngraph LR\n  A-->B\n```\n````\n";
        assert_eq!(detect_markdown_diagrams(nested), MarkdownDiagrams::default());
    }

    #[test]
    fn stage_diagram_writes_private_content_addressed_file() {
        let staged = stage_diagram(
            DiagramKind::Mermaid,
            "flowchart LR\n  A --> B\n",
            Some("Test Flow / Check"),
        )
        .unwrap();
        assert!(staged.path.is_file());
        assert_eq!(staged.path.extension().and_then(|e| e.to_str()), Some("mmd"));
        assert_eq!(fs::read_to_string(&staged.path).unwrap(), "flowchart LR\n  A --> B\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&staged.path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let staged_again = stage_diagram(
            DiagramKind::Mermaid,
            "flowchart LR\n  A --> B\n",
            Some("Test Flow / Check"),
        )
        .unwrap();
        assert_eq!(staged.path, staged_again.path);
        let _ = fs::remove_file(&staged.path);
    }

    #[test]
    fn strip_ansi_handles_esc_before_multibyte_utf8_without_panic() {
        assert_eq!(strip_ansi("\x1béhello"), "éhello");
        assert_eq!(strip_ansi("\x1b[31mrojo\x1b[0m"), "rojo");
        assert_eq!(strip_ansi("\x1b]0;título\x07ok"), "ok");
        assert_eq!(strip_ansi("\x1b[étext"), "étext");
    }

    #[test]
    fn bare_scanner_recognizes_unindented_mermaid_nodes_and_multiline_or_oneline_dot() {
        let mmd = "flowchart LR\nA[Start]\nA --> B[End]\n";
        let found = extract_diagrams(mmd);
        assert_eq!(found.len(), 1);
        assert!(found[0].source.contains("A[Start]"));
        assert!(found[0].source.contains("A --> B[End]"));

        let dot_multiline = "digraph G\n{\n  a -> b;\n}\n";
        let found = extract_diagrams(dot_multiline);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, DiagramKind::Dot);
        assert_eq!(found[0].title, "digraph G");

        let dot_oneline = "digraph { a }\n";
        let found = extract_diagrams(dot_oneline);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, DiagramKind::Dot);
    }

    #[test]
    fn detects_and_preprocesses_blockquoted_fences_and_aliases() {
        let md = "> ```mmd\n> sequenceDiagram\n>   A->>B: fix #2740\n> ```\n\n> ```gv\n> digraph { a -> b }\n> ```\n";
        assert_eq!(
            detect_markdown_diagrams(md),
            MarkdownDiagrams {
                has_mermaid: true,
                has_dot: true,
            }
        );
        let out = preprocess_markdown_mermaid(md);
        assert!(out.contains("fix #35;2740"));
    }
}
