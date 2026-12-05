use std::collections::HashMap;

use anyhow::{Result, bail};

use crate::term_text;

#[derive(Debug, Clone, Copy)]
pub struct HtmlLimits {
    pub max_input: usize,
    pub max_nodes: usize,
    pub max_depth: usize,
    pub max_output: usize,
    pub max_math: usize,
}

impl Default for HtmlLimits {
    fn default() -> Self {
        Self {
            max_input: 16 * 1024 * 1024,
            max_nodes: 400_000,
            max_depth: 256,
            max_output: 4 * 1024 * 1024,
            max_math: 4096,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlDoc {
    pub title: Option<String>,
    pub markdown: String,
    pub text_chars: usize,
    pub words: usize,
}

pub fn is_readable(doc: &HtmlDoc) -> bool {
    doc.text_chars >= 200 && doc.words >= 40
}

/// Hard cap on images collected per document.
pub const MAX_IMAGES: usize = 40;

/// How wide the article itself asked for a figure, before any damage from the
/// desktop layout is undone by the reader.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ImageWidthHint {
    Percent(f32),
    Px(f32),
}

/// One `<img>` found while converting HTML.
///
/// `markdown` holds a unique placeholder token in place of the image, so the
/// caller can fetch the bytes and then swap the token for a real Markdown image
/// (or for a plain placeholder when the download fails).
#[derive(Debug, Clone, PartialEq)]
pub struct ExtractedImage {
    pub token: String,
    pub src: String,
    pub alt: String,
    pub width_hint: Option<ImageWidthHint>,
}

fn parse_css_number(raw: &str) -> Option<f32> {
    let trimmed = raw.trim();
    let end = trimmed
        .find(|ch: char| !(ch.is_ascii_digit() || ch == '.'))
        .unwrap_or(trimmed.len());
    if end == 0 {
        return None;
    }
    let value: f32 = trimmed[..end].parse().ok()?;
    if !value.is_finite() || value <= 0.0 {
        return None;
    }
    Some(value)
}

fn width_hint_from_value(value: &str) -> Option<ImageWidthHint> {
    let value = value.trim();
    if let Some(percent) = value.strip_suffix('%') {
        return parse_css_number(percent).map(|v| ImageWidthHint::Percent(v.min(100.0)));
    }
    if let Some(px) = value
        .strip_suffix("px")
        .or_else(|| value.strip_suffix("PX"))
    {
        return parse_css_number(px).map(ImageWidthHint::Px);
    }
    parse_css_number(value).map(ImageWidthHint::Px)
}

/// Reads a sizing hint out of an HTML `width` attribute or a CSS `width`
/// declaration, ignoring other declarations and units they do not understand.
pub fn extract_css_width_hint(
    width_attr: Option<&str>,
    style_attr: Option<&str>,
) -> Option<ImageWidthHint> {
    if let Some(width) = width_attr
        && let Some(hint) = width_hint_from_value(width)
    {
        return Some(hint);
    }
    for decl in style_attr?.split(';') {
        let Some((name, value)) = decl.split_once(':') else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case("width")
            && let Some(hint) = width_hint_from_value(value)
        {
            return Some(hint);
        }
    }
    None
}

const CP1252_HIGH: [u32; 32] = [
    0x20AC, 0xFFFD, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0xFFFD, 0x017D, 0xFFFD, 0xFFFD, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0xFFFD, 0x017E, 0x0178,
];

fn is_latin1_content_type(content_type: &str) -> bool {
    let lower = content_type.to_ascii_lowercase();
    lower.contains("iso-8859-1") || lower.contains("windows-1252") || lower.contains("cp1252")
}

fn decode_cp1252(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        match b {
            0x00..=0x7F => out.push(b as char),
            0x80..=0x9F => {
                let cp = CP1252_HIGH[(b - 0x80) as usize];
                out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
            }
            0xA0..=0xFF => out.push(b as char),
        }
    }
    out
}

pub fn decode_html_bytes(bytes: &[u8], content_type: Option<&str>) -> String {
    let decoded = match content_type {
        Some(ct) if is_latin1_content_type(ct) => decode_cp1252(bytes),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    };
    match decoded.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_string(),
        None => decoded,
    }
}

fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    let last = h.len() - n.len();
    for i in 0..=last {
        if !h[i].eq_ignore_ascii_case(&n[0]) {
            continue;
        }
        if h[i..i + n.len()]
            .iter()
            .zip(n)
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
            && hay.is_char_boundary(i)
        {
            return Some(i);
        }
    }
    None
}

fn named_entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "mdash" => " - ",
        "ndash" => "-",
        "rsquo" => "'",
        "lsquo" => "'",
        "rdquo" => "\"",
        "ldquo" => "\"",
        "hellip" => "\u{2026}",
        "copy" => "\u{a9}",
        "times" => "\u{d7}",
        "minus" => "\u{2212}",
        _ => return None,
    })
}

fn valid_codepoint(cp: u32) -> Option<char> {
    if (0xD800..=0xDFFF).contains(&cp) || cp > 0x10FFFF {
        return None;
    }
    if cp < 0x20 && !matches!(cp, 0x09 | 0x0A | 0x0D) {
        return None;
    }
    if (0x7F..=0x9F).contains(&cp) {
        return None;
    }
    char::from_u32(cp)
}

fn parse_entity_at(s: &str) -> Option<(Option<&'static str>, Option<char>, usize)> {
    let bytes = s.as_bytes();
    if bytes.first() != Some(&b'&') {
        return None;
    }
    if bytes.get(1) == Some(&b'#') {
        let (radix, start) = match bytes.get(2) {
            Some(&b'x') | Some(&b'X') => (16, 3),
            _ => (10, 2),
        };
        let mut j = start;
        while j < bytes.len() && j - start < 8 && (bytes[j] as char).is_digit(radix) {
            j += 1;
        }
        if j == start || bytes.get(j) != Some(&b';') {
            return None;
        }
        let cp = u32::from_str_radix(&s[start..j], radix).ok()?;
        return Some((None, valid_codepoint(cp), j + 1));
    }
    let mut j = 1;
    while j < bytes.len() && j <= 10 && bytes[j].is_ascii_alphanumeric() {
        j += 1;
    }
    if j == 1 || bytes.get(j) != Some(&b';') {
        return None;
    }
    let name = s[1..j].to_ascii_lowercase();
    Some((named_entity(&name), None, j + 1))
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'&' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'&' {
                i += 1;
            }
            out.push_str(&s[start..i]);
            continue;
        }
        match parse_entity_at(&s[i..]) {
            Some((named, ch, consumed)) => {
                if let Some(text) = named {
                    out.push_str(text);
                }
                if let Some(ch) = ch {
                    out.push(ch);
                }
                i += consumed;
            }
            None => {
                out.push('&');
                i += 1;
            }
        }
    }
    out
}

fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{200e}'
            | '\u{200f}'
            | '\u{061c}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
    )
}

fn strip_unsafe_chars(raw: &str, keep_newlines: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut iter = raw.chars().peekable();
    while let Some(ch) = iter.next() {
        if ch == '\u{1b}' {
            match iter.peek() {
                Some('[') => {
                    iter.next();
                    for c in iter.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    iter.next();
                    for c in iter.by_ref() {
                        if c == '\u{07}' {
                            break;
                        }
                        if c == '\u{1b}' {
                            if iter.peek() == Some(&'\\') {
                                iter.next();
                            }
                            break;
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        if is_bidi_control(ch) {
            continue;
        }
        if keep_newlines && (ch == '\n' || ch == '\t') {
            out.push(ch);
            continue;
        }
        if ch.is_control() {
            out.push(' ');
            continue;
        }
        out.push(ch);
    }
    out
}

fn clean_inline_text(raw: &str) -> String {
    let stripped = strip_unsafe_chars(raw, false);
    let mut out = String::with_capacity(stripped.len() + 1);
    let mut pending = false;
    for ch in stripped.chars() {
        if ch.is_whitespace() {
            pending = true;
            continue;
        }
        if pending {
            out.push(' ');
            pending = false;
        }
        out.push(ch);
    }
    if pending {
        out.push(' ');
    }
    out
}

fn clean_block_text(raw: &str) -> String {
    strip_unsafe_chars(raw, true)
}

fn needs_escape(ch: char) -> bool {
    matches!(
        ch,
        '\\' | '<' | '>' | '#' | '@' | '$' | '`' | '*' | '_' | '[' | ']' | '|' | '~' | '!' | '{'
    )
}

fn escape_inline_into(out: &mut String, text: &str) {
    for ch in text.chars() {
        if needs_escape(ch) {
            out.push('\\');
        }
        out.push(ch);
    }
}

fn longest_backtick_run(s: &str) -> usize {
    let mut longest = 0;
    let mut current = 0;
    for ch in s.chars() {
        if ch == '`' {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    longest
}

fn code_span(content: &str) -> String {
    if content.is_empty() {
        return String::new();
    }
    let fence = "`".repeat((longest_backtick_run(content) + 1).max(1));
    if content.starts_with('`')
        || content.ends_with('`')
        || content.starts_with(' ')
        || content.ends_with(' ')
    {
        format!("{fence} {content} {fence}")
    } else {
        format!("{fence}{content}{fence}")
    }
}

fn fenced_block(content: &str, lang: &str) -> String {
    let fence = "`".repeat((longest_backtick_run(content) + 1).max(3));
    let mut out = String::with_capacity(content.len() + fence.len() * 2 + lang.len() + 8);
    out.push_str(&fence);
    out.push_str(lang);
    out.push('\n');
    out.push_str(content.trim_end_matches('\n'));
    out.push('\n');
    out.push_str(&fence);
    out
}

fn image_placeholder(alt: Option<&str>) -> String {
    let cleaned = alt.map(clean_inline_text).unwrap_or_default();
    let alt = cleaned.trim();
    if alt.is_empty() {
        return "[image]".to_string();
    }
    let mut out = String::from("[image: ");
    escape_inline_into(&mut out, alt);
    out.push(']');
    out
}

const MATH_DENY: [&str; 11] = [
    "#",
    "$",
    "\\def",
    "\\newcommand",
    "\\renewcommand",
    "\\let",
    "\\catcode",
    "\\input",
    "\\include",
    "\\usepackage",
    "\\csname",
];

fn looks_like_math(inner: &str) -> bool {
    if inner.is_empty() || inner.chars().any(char::is_whitespace) {
        return false;
    }
    inner.contains('\\')
        || inner.contains('^')
        || inner.contains('_')
        || inner.contains('=')
        || inner.chars().all(|c| c.is_ascii_alphabetic())
}

fn math_is_safe(tex: &str, limits: &HtmlLimits) -> bool {
    if tex.is_empty() || tex.len() > limits.max_math {
        return false;
    }
    let squeezed: String = tex.chars().filter(|c| !c.is_whitespace()).collect();
    MATH_DENY
        .iter()
        .all(|needle| !tex.contains(needle) && !squeezed.contains(needle))
}

fn math_markdown(tex: &str, display: bool, limits: &HtmlLimits) -> String {
    let cleaned = clean_block_text(tex);
    let tex = cleaned.trim();
    if tex.is_empty() {
        return String::new();
    }
    if math_is_safe(tex, limits) {
        if display {
            format!("$${tex}$$")
        } else {
            format!("${tex}$")
        }
    } else {
        code_span(tex)
    }
}

enum TextChunk<'a> {
    Text(&'a str),
    Math { tex: &'a str, display: bool },
}

/// Splits a cleaned text run at MathJax `\( \)` / `\[ \]` delimiters.
///
/// Math that fails the MiTeX denylist stays in the surrounding text chunk, so
/// it is escaped as literal characters instead of becoming `$` math.
fn split_mathjax<'a>(text: &'a str, limits: &HtmlLimits) -> Vec<TextChunk<'a>> {
    if !text.contains("\\(") && !text.contains("\\[") {
        return vec![TextChunk::Text(text)];
    }
    let bytes = text.as_bytes();
    let mut chunks: Vec<TextChunk<'a>> = Vec::new();
    let mut last = 0usize;
    let mut i = 0usize;
    let mut inline_searched = 0usize;
    let mut display_searched = 0usize;
    while i + 1 < bytes.len() {
        let display = match (bytes[i], bytes[i + 1]) {
            (b'\\', b'(') => false,
            (b'\\', b'[') => true,
            _ => {
                i += 1;
                continue;
            }
        };
        let closer = if display { "\\]" } else { "\\)" };
        let searched = if display {
            &mut display_searched
        } else {
            &mut inline_searched
        };
        let from = (i + 2).max(*searched).min(text.len());
        match text[from..].find(closer) {
            Some(offset) => {
                let close = from + offset;
                *searched = close + 2;
                let inner = &text[i + 2..close];
                let tex = inner.trim();
                let safe = !tex.is_empty()
                    && inner.len() <= limits.max_math
                    && (display || !inner.contains('\n'))
                    && math_is_safe(tex, limits);
                if safe {
                    if last < i {
                        chunks.push(TextChunk::Text(&text[last..i]));
                    }
                    chunks.push(TextChunk::Math { tex, display });
                    last = close + 2;
                    i = close + 2;
                } else {
                    i += 2;
                }
            }
            None => {
                // No closer left in the run: stop paying for it.
                *searched = text.len();
                i += 2;
            }
        }
    }
    if chunks.is_empty() {
        return vec![TextChunk::Text(text)];
    }
    if last < text.len() {
        chunks.push(TextChunk::Text(&text[last..]));
    }
    chunks
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tag {
    Doc,
    Article,
    Main,
    Body,
    Html,
    Div,
    Section,
    P,
    Span,
    H1,
    H2,
    H3,
    H4,
    H5,
    H6,
    Pre,
    Code,
    Ul,
    Ol,
    Li,
    Blockquote,
    A,
    Strong,
    B,
    Em,
    I,
    Br,
    Hr,
    Img,
    Table,
    Thead,
    Tbody,
    Tfoot,
    Tr,
    Th,
    Td,
    Caption,
    Math,
    Annotation,
    Figure,
    Figcaption,
    Dl,
    Dt,
    Dd,
    Sup,
    Sub,
    Small,
    Other,
}

const TAG_TABLE: &[(&str, Tag)] = &[
    ("article", Tag::Article),
    ("main", Tag::Main),
    ("body", Tag::Body),
    ("html", Tag::Html),
    ("div", Tag::Div),
    ("section", Tag::Section),
    ("p", Tag::P),
    ("span", Tag::Span),
    ("h1", Tag::H1),
    ("h2", Tag::H2),
    ("h3", Tag::H3),
    ("h4", Tag::H4),
    ("h5", Tag::H5),
    ("h6", Tag::H6),
    ("pre", Tag::Pre),
    ("code", Tag::Code),
    ("ul", Tag::Ul),
    ("ol", Tag::Ol),
    ("li", Tag::Li),
    ("blockquote", Tag::Blockquote),
    ("a", Tag::A),
    ("strong", Tag::Strong),
    ("b", Tag::B),
    ("em", Tag::Em),
    ("i", Tag::I),
    ("br", Tag::Br),
    ("hr", Tag::Hr),
    ("img", Tag::Img),
    ("table", Tag::Table),
    ("thead", Tag::Thead),
    ("tbody", Tag::Tbody),
    ("tfoot", Tag::Tfoot),
    ("tr", Tag::Tr),
    ("th", Tag::Th),
    ("td", Tag::Td),
    ("caption", Tag::Caption),
    ("math", Tag::Math),
    ("annotation", Tag::Annotation),
    ("figure", Tag::Figure),
    ("figcaption", Tag::Figcaption),
    ("dl", Tag::Dl),
    ("dt", Tag::Dt),
    ("dd", Tag::Dd),
    ("sup", Tag::Sup),
    ("sub", Tag::Sub),
    ("small", Tag::Small),
];

fn map_tag(name: &str) -> Tag {
    for &(n, tag) in TAG_TABLE {
        if name.eq_ignore_ascii_case(n) {
            return tag;
        }
    }
    Tag::Other
}

const VOID_TAGS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

fn is_void(name: &str) -> bool {
    VOID_TAGS.iter().any(|n| name.eq_ignore_ascii_case(n))
}

const DROP_TAGS: &[&str] = &[
    "style", "noscript", "template", "svg", "iframe", "object", "embed", "form", "button", "input",
    "select", "option", "optgroup", "textarea", "nav", "header", "footer", "aside", "canvas",
    "video", "audio", "head", "meta", "link", "base", "source", "track", "param", "map",
    "frameset", "frame", "applet", "dialog", "menu", "datalist", "output", "progress", "meter",
];

fn is_drop_name(name: &str) -> bool {
    DROP_TAGS.iter().any(|n| name.eq_ignore_ascii_case(n))
}

fn is_raw_text(name: &str) -> bool {
    ["script", "style", "textarea", "title"]
        .iter()
        .any(|n| name.eq_ignore_ascii_case(n))
}

fn role_hidden(role: &str) -> bool {
    ["navigation", "banner", "contentinfo", "complementary"]
        .iter()
        .any(|r| role.eq_ignore_ascii_case(r))
}

fn usable_src(value: Option<&str>) -> Option<&str> {
    let trimmed = value?.trim();
    if trimmed.is_empty() || trimmed.to_ascii_lowercase().starts_with("data:") {
        return None;
    }
    Some(trimmed)
}

/// `<img>` source, preferring real `src` and falling back to `data-src` for
/// lazy-loaded images (where `src` is often empty or a `data:` placeholder).
fn image_src(info: &TagInfo) -> Option<String> {
    usable_src(info.src.as_deref())
        .or_else(|| usable_src(info.data_src.as_deref()))
        .map(str::to_string)
}

struct DomNode {
    tag: Tag,
    is_text: bool,
    text: String,
    href: Option<String>,
    src: Option<String>,
    alt: Option<String>,
    class: Option<String>,
    ty: Option<String>,
    encoding: Option<String>,
    role: Option<String>,
    width: Option<String>,
    style: Option<String>,
    width_hint: Option<ImageWidthHint>,
    display: bool,
    parent: usize,
    children: Vec<usize>,
}

impl DomNode {
    fn element(tag: Tag) -> Self {
        Self {
            tag,
            is_text: false,
            text: String::new(),
            href: None,
            src: None,
            alt: None,
            class: None,
            ty: None,
            encoding: None,
            role: None,
            width: None,
            style: None,
            width_hint: None,
            display: false,
            parent: 0,
            children: Vec::new(),
        }
    }

    fn text(text: String) -> Self {
        let mut node = Self::element(Tag::Other);
        node.is_text = true;
        node.text = text;
        node
    }
}

struct Dom {
    nodes: Vec<DomNode>,
}

struct TagInfo {
    name_start: usize,
    name_end: usize,
    closing: bool,
    self_closing: bool,
    href: Option<String>,
    src: Option<String>,
    data_src: Option<String>,
    alt: Option<String>,
    id: Option<String>,
    class: Option<String>,
    ty: Option<String>,
    encoding: Option<String>,
    role: Option<String>,
    display: Option<String>,
    width: Option<String>,
    style: Option<String>,
    datetime: Option<String>,
    property: Option<String>,
    meta_name: Option<String>,
    content: Option<String>,
    hidden: bool,
    aria_hidden: bool,
}

fn is_space_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0C | 0x0B)
}

fn parse_tag_at(html: &str, i: usize) -> Option<(TagInfo, usize)> {
    let b = html.as_bytes();
    let n = b.len();
    let mut j = i + 1;
    if j >= n {
        return None;
    }
    let closing = b[j] == b'/';
    if closing {
        j += 1;
    }
    while j < n && is_space_byte(b[j]) {
        j += 1;
    }
    let name_start = j;
    while j < n && (b[j].is_ascii_alphanumeric() || matches!(b[j], b'-' | b'_' | b':')) {
        j += 1;
    }
    if j == name_start {
        return None;
    }
    let mut info = TagInfo {
        name_start,
        name_end: j,
        closing,
        self_closing: false,
        href: None,
        src: None,
        data_src: None,
        alt: None,
        id: None,
        class: None,
        ty: None,
        encoding: None,
        role: None,
        display: None,
        width: None,
        style: None,
        datetime: None,
        property: None,
        meta_name: None,
        content: None,
        hidden: false,
        aria_hidden: false,
    };
    let element = &html[info.name_start..info.name_end];
    let wants_size = ["img", "div", "figure"]
        .iter()
        .any(|name| element.eq_ignore_ascii_case(name));
    let wants_time = element.eq_ignore_ascii_case("time");
    let wants_meta = element.eq_ignore_ascii_case("meta");
    loop {
        while j < n && is_space_byte(b[j]) {
            j += 1;
        }
        if j >= n {
            break;
        }
        if b[j] == b'>' {
            j += 1;
            break;
        }
        if b[j] == b'/' {
            info.self_closing = true;
            j += 1;
            continue;
        }
        let attr_start = j;
        while j < n && !is_space_byte(b[j]) && !matches!(b[j], b'=' | b'>' | b'/') {
            j += 1;
        }
        if j == attr_start {
            j += 1;
            continue;
        }
        let attr_name = &html[attr_start..j];
        while j < n && is_space_byte(b[j]) {
            j += 1;
        }
        let mut value: Option<String> = None;
        if j < n && b[j] == b'=' {
            j += 1;
            while j < n && is_space_byte(b[j]) {
                j += 1;
            }
            if j < n && (b[j] == b'"' || b[j] == b'\'') {
                let quote = b[j];
                j += 1;
                let vstart = j;
                while j < n && b[j] != quote {
                    j += 1;
                }
                value = Some(decode_entities(&html[vstart..j]));
                if j < n {
                    j += 1;
                }
            } else {
                let vstart = j;
                while j < n && !is_space_byte(b[j]) && b[j] != b'>' {
                    j += 1;
                }
                value = Some(decode_entities(&html[vstart..j]));
            }
        }
        if attr_name.eq_ignore_ascii_case("href") {
            info.href = value;
        } else if attr_name.eq_ignore_ascii_case("src") {
            info.src = value;
        } else if attr_name.eq_ignore_ascii_case("data-src") {
            info.data_src = value;
        } else if attr_name.eq_ignore_ascii_case("alt") || attr_name.eq_ignore_ascii_case("alttext")
        {
            info.alt = value;
        } else if attr_name.eq_ignore_ascii_case("id") {
            info.id = value;
        } else if attr_name.eq_ignore_ascii_case("class") {
            info.class = value;
        } else if attr_name.eq_ignore_ascii_case("type") {
            info.ty = value;
        } else if attr_name.eq_ignore_ascii_case("encoding") {
            info.encoding = value;
        } else if attr_name.eq_ignore_ascii_case("role") {
            info.role = value;
        } else if attr_name.eq_ignore_ascii_case("display") {
            info.display = value;
        } else if wants_size && attr_name.eq_ignore_ascii_case("width") {
            info.width = value;
        } else if wants_size && attr_name.eq_ignore_ascii_case("style") {
            info.style = value;
        } else if wants_time && attr_name.eq_ignore_ascii_case("datetime") {
            info.datetime = value;
        } else if wants_meta && attr_name.eq_ignore_ascii_case("property") {
            info.property = value;
        } else if wants_meta && attr_name.eq_ignore_ascii_case("name") {
            info.meta_name = value;
        } else if wants_meta && attr_name.eq_ignore_ascii_case("content") {
            info.content = value;
        } else if attr_name.eq_ignore_ascii_case("hidden") {
            info.hidden = true;
        } else if attr_name.eq_ignore_ascii_case("aria-hidden") {
            info.aria_hidden = value
                .as_deref()
                .map(|v| v.trim().eq_ignore_ascii_case("true"))
                .unwrap_or(true);
        }
    }
    Some((info, j))
}

struct Builder {
    nodes: Vec<DomNode>,
    stack: Vec<usize>,
    flat_depth: usize,
    skip_depth: usize,
    max_nodes: usize,
    max_depth: usize,
}

impl Builder {
    fn new(limits: &HtmlLimits) -> Self {
        Self {
            nodes: vec![DomNode::element(Tag::Doc)],
            stack: vec![0],
            flat_depth: 0,
            skip_depth: 0,
            max_nodes: limits.max_nodes.max(2),
            max_depth: limits.max_depth.max(1),
        }
    }

    fn current(&self) -> usize {
        *self.stack.last().unwrap_or(&0)
    }

    fn full(&self) -> bool {
        self.nodes.len() >= self.max_nodes
    }

    fn add_text(&mut self, raw: &str) {
        if raw.is_empty() {
            return;
        }
        if self.skip_depth > 0 {
            return;
        }
        if self.full() {
            return;
        }
        let decoded = decode_entities(raw);
        if decoded.is_empty() {
            return;
        }
        let parent = self.current();
        if let Some(&last) = self.nodes[parent].children.last()
            && self.nodes[last].is_text
        {
            self.nodes[last].text.push_str(&decoded);
            return;
        }
        let idx = self.nodes.len();
        self.nodes.push(DomNode::text(decoded));
        self.nodes[parent].children.push(idx);
    }

    fn add_element(&mut self, tag: Tag, info: &TagInfo, display: bool) -> Option<usize> {
        if self.full() {
            return None;
        }
        let parent = self.current();
        let mut node = DomNode::element(tag);
        node.href = info.href.clone();
        if tag == Tag::Img {
            node.src = image_src(info);
        }
        if matches!(tag, Tag::Img | Tag::Div | Tag::Figure) {
            node.width = info.width.clone();
            node.style = info.style.clone();
            node.width_hint = extract_css_width_hint(info.width.as_deref(), info.style.as_deref());
        }
        node.alt = info.alt.clone();
        node.class = info.class.clone();
        node.ty = info.ty.clone();
        node.encoding = info.encoding.clone();
        node.role = info.role.clone();
        node.display = display;
        node.parent = parent;
        let idx = self.nodes.len();
        self.nodes.push(node);
        self.nodes[parent].children.push(idx);
        Some(idx)
    }
}

fn consume_raw_text(html: &str, from: usize, name: &str) -> (String, usize) {
    let needle = format!("</{name}");
    let rest = &html[from..];
    match find_ci(rest, &needle) {
        Some(pos) => {
            let content = rest[..pos].to_string();
            let after = from + pos + needle.len();
            let end = match html[after..].find('>') {
                Some(gt) => after + gt + 1,
                None => html.len(),
            };
            (content, end)
        }
        None => (rest.to_string(), html.len()),
    }
}

/// Colah, Karpathy, and friends size a figure by wrapping it in a `<div>` or
/// `<figure>` that carries the inline `width`, so the `<img>` itself has none.
fn inherit_wrapped_width_hints(nodes: &mut [DomNode]) {
    let mut inherited: Vec<(usize, ImageWidthHint)> = Vec::new();
    for node in nodes.iter() {
        if !matches!(node.tag, Tag::Div | Tag::Figure) {
            continue;
        }
        let Some(hint) = extract_css_width_hint(node.width.as_deref(), node.style.as_deref())
        else {
            continue;
        };
        let mut only_image: Option<usize> = None;
        let mut wraps_one_image = true;
        for &child in &node.children {
            let child_node = &nodes[child];
            if child_node.is_text {
                if !child_node.text.trim().is_empty() {
                    wraps_one_image = false;
                    break;
                }
                continue;
            }
            if child_node.tag != Tag::Img || only_image.is_some() {
                wraps_one_image = false;
                break;
            }
            only_image = Some(child);
        }
        if wraps_one_image && let Some(child) = only_image {
            inherited.push((child, hint));
        }
    }
    for (child, hint) in inherited {
        if nodes[child].width_hint.is_none() {
            nodes[child].width_hint = Some(hint);
        }
    }
}

fn is_boilerplate_token(tok: &str) -> bool {
    matches!(
        tok,
        "footer"
            | "site-footer"
            | "page-footer"
            | "comments"
            | "disqus"
            | "disqus_thread"
            | "related"
            | "related-posts"
            | "more-posts"
            | "sidebar"
            | "social-share"
            | "newsletter"
            | "subscribe"
            | "cookie-banner"
            | "navbar"
            | "nav-menu"
    )
}

fn is_boilerplate_attr(id: Option<&str>, class: Option<&str>) -> bool {
    if let Some(id) = id {
        let lower = id.trim().to_ascii_lowercase();
        if is_boilerplate_token(lower.as_str()) {
            return true;
        }
    }
    if let Some(class) = class {
        for tok in class.split_ascii_whitespace() {
            let lower = tok.to_ascii_lowercase();
            if is_boilerplate_token(lower.as_str()) {
                return true;
            }
        }
    }
    false
}

fn build_dom(html: &str, limits: &HtmlLimits) -> Dom {
    let mut b = Builder::new(limits);
    let bytes = html.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    while i < n {
        if b.full() {
            break;
        }
        if bytes[i] != b'<' {
            let start = i;
            while i < n && bytes[i] != b'<' {
                i += 1;
            }
            b.add_text(&html[start..i]);
            continue;
        }
        if html[i..].starts_with("<!--") {
            i = match html[i + 4..].find("-->") {
                Some(pos) => i + 4 + pos + 3,
                None => n,
            };
            continue;
        }
        if html[i..].starts_with("<!") || html[i..].starts_with("<?") {
            i = match html[i..].find('>') {
                Some(pos) => i + pos + 1,
                None => n,
            };
            continue;
        }
        let Some((info, next)) = parse_tag_at(html, i) else {
            b.add_text("<");
            i += 1;
            continue;
        };
        i = next;
        let name = &html[info.name_start..info.name_end];

        if b.skip_depth > 0 {
            if info.closing {
                b.skip_depth -= 1;
            } else if !info.self_closing && !is_void(name) {
                if is_raw_text(name) {
                    let (_, after) = consume_raw_text(html, i, name);
                    i = after;
                } else {
                    b.skip_depth += 1;
                }
            }
            continue;
        }

        if info.closing {
            if b.flat_depth > 0 {
                b.flat_depth -= 1;
                continue;
            }
            let wanted = map_tag(name);
            if wanted != Tag::Other {
                let from = b.stack.len().saturating_sub(64);
                let mut found = None;
                for pos in (from..b.stack.len()).rev() {
                    if b.nodes[b.stack[pos]].tag == wanted {
                        found = Some(pos);
                        break;
                    }
                }
                if let Some(pos) = found {
                    b.stack.truncate(pos);
                }
            }
            continue;
        }

        if is_raw_text(name) {
            let (content, after) = consume_raw_text(html, i, name);
            i = after;
            if name.eq_ignore_ascii_case("script") {
                let ty = info.ty.as_deref().unwrap_or("").trim().to_ascii_lowercase();
                if ty.starts_with("math/tex") {
                    let display = ty.contains("mode=display");
                    if let Some(idx) = b.add_element(Tag::Math, &info, display) {
                        b.nodes[idx].text = content;
                    }
                }
            }
            continue;
        }

        let drop = is_drop_name(name)
            || info.hidden
            || info.aria_hidden
            || info.role.as_deref().map(role_hidden).unwrap_or(false)
            || is_boilerplate_attr(info.id.as_deref(), info.class.as_deref());
        if drop {
            if !is_void(name) && !info.self_closing {
                b.skip_depth = 1;
            }
            continue;
        }

        let tag = map_tag(name);
        let display = info
            .display
            .as_deref()
            .map(|v| v.trim().eq_ignore_ascii_case("block"))
            .unwrap_or(false);
        let idx = b.add_element(tag, &info, display);

        if is_void(name) || info.self_closing {
            continue;
        }
        if let Some(idx) = idx {
            if b.flat_depth > 0 {
                b.flat_depth += 1;
            } else if b.stack.len() > b.max_depth {
                b.flat_depth = 1;
            } else {
                b.stack.push(idx);
            }
        }
    }
    let mut nodes = b.nodes;
    inherit_wrapped_width_hints(&mut nodes);
    Dom { nodes }
}

fn collect_text(dom: &Dom, idx: usize) -> String {
    let mut out = String::new();
    let mut stack = vec![idx];
    while let Some(cur) = stack.pop() {
        let node = &dom.nodes[cur];
        if node.is_text {
            out.push_str(&node.text);
            continue;
        }
        if node.tag == Tag::Br {
            out.push('\n');
            continue;
        }
        for &child in node.children.iter().rev() {
            stack.push(child);
        }
    }
    out
}

fn is_block_like(tag: Tag) -> bool {
    matches!(
        tag,
        Tag::Div
            | Tag::Section
            | Tag::Article
            | Tag::P
            | Tag::H1
            | Tag::H2
            | Tag::H3
            | Tag::H4
            | Tag::H5
            | Tag::H6
            | Tag::Ul
            | Tag::Ol
            | Tag::Li
            | Tag::Blockquote
            | Tag::Pre
            | Tag::Table
            | Tag::Hr
            | Tag::Br
            | Tag::Img
    )
}

/// True when the subtree under `idx` holds block layout (a card) or an image,
/// so wrapping it inline would emit broken Markdown like `[...\n\n...](url)`.
fn contains_block_or_image(dom: &Dom, idx: usize) -> bool {
    let mut stack = vec![idx];
    while let Some(cur) = stack.pop() {
        let node = &dom.nodes[cur];
        if node.is_text {
            continue;
        }
        if cur != idx && is_block_like(node.tag) {
            return true;
        }
        for &child in node.children.iter().rev() {
            stack.push(child);
        }
    }
    false
}

fn collapse_inline(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn escaped_label(raw: &str) -> String {
    let cleaned = term_text::sanitize(raw, 300);
    let collapsed = collapse_inline(&cleaned);
    let mut out = String::new();
    escape_inline_into(&mut out, collapsed.trim());
    if out.ends_with('\\') {
        out.pop();
    }
    out
}

/// `inline_render` already escapes inline Markdown, so escaping again here
/// turned `\[German\]` into a literal `\\[German\\]` in the rendered PDF.
fn rendered_label(raw: &str) -> String {
    let collapsed = collapse_inline(raw);
    let trimmed = collapsed.trim();
    // A dangling escape would swallow the `]` that closes the link label.
    trimmed.strip_suffix('\\').unwrap_or(trimmed).to_string()
}

fn inline_link_label(dom: &Dom, idx: usize, base_url: Option<&str>, limits: &HtmlLimits) -> String {
    let mut buf = String::new();
    for &child in &dom.nodes[idx].children {
        inline_render(dom, child, &mut buf, base_url, limits);
    }
    rendered_label(&buf)
}

/// Concise label for a card-style link: the first heading when there is one,
/// otherwise the collapsed text inside the link.
fn block_link_label(dom: &Dom, idx: usize) -> String {
    let mut stack = vec![idx];
    while let Some(cur) = stack.pop() {
        let node = &dom.nodes[cur];
        if node.is_text {
            continue;
        }
        if cur != idx && heading_level(node.tag).is_some() {
            let label = escaped_label(&collect_text(dom, cur));
            if !label.is_empty() {
                return label;
            }
        }
        for &child in node.children.iter().rev() {
            stack.push(child);
        }
    }
    escaped_label(&collect_text(dom, idx))
}

fn plain_len(dom: &Dom, idx: usize) -> usize {
    let mut total = 0;
    let mut stack = vec![idx];
    while let Some(cur) = stack.pop() {
        let node = &dom.nodes[cur];
        if node.is_text {
            total += node.text.chars().filter(|c| !c.is_whitespace()).count();
            if total >= 50 {
                return total;
            }
            continue;
        }
        for &child in node.children.iter().rev() {
            stack.push(child);
        }
    }
    total
}

fn select_root(dom: &Dom) -> usize {
    let mut fallback: Option<usize> = None;
    for (idx, node) in dom.nodes.iter().enumerate() {
        if node.tag != Tag::Article {
            continue;
        }
        let len = plain_len(dom, idx);
        if len >= 50 {
            return idx;
        }
        if fallback.is_none() && len > 0 {
            fallback = Some(idx);
        }
    }
    if let Some(idx) = fallback {
        return idx;
    }
    for (idx, node) in dom.nodes.iter().enumerate() {
        let is_main = node.tag == Tag::Main
            || node
                .role
                .as_deref()
                .map(|r| r.trim().eq_ignore_ascii_case("main"))
                .unwrap_or(false);
        if is_main {
            return idx;
        }
    }
    for (idx, node) in dom.nodes.iter().enumerate() {
        if node.tag == Tag::Body {
            return idx;
        }
    }
    0
}

fn math_source(dom: &Dom, idx: usize) -> String {
    let node = &dom.nodes[idx];
    if let Some(alt) = &node.alt
        && !alt.trim().is_empty()
    {
        return alt.clone();
    }
    if !node.text.trim().is_empty() {
        return node.text.clone();
    }
    let mut stack = vec![idx];
    while let Some(cur) = stack.pop() {
        for &child in dom.nodes[cur].children.iter().rev() {
            stack.push(child);
        }
        let node = &dom.nodes[cur];
        if node.tag == Tag::Annotation {
            let is_tex = node
                .encoding
                .as_deref()
                .map(|e| e.to_ascii_lowercase().contains("tex"))
                .unwrap_or(false);
            if is_tex {
                let text = collect_text(dom, cur);
                if !text.trim().is_empty() {
                    return text;
                }
            }
        }
    }
    collect_text(dom, idx)
}

fn has_scheme(lower: &str) -> bool {
    let bytes = lower.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_alphabetic() {
        return false;
    }
    for (i, &b) in bytes.iter().enumerate().skip(1).take(17) {
        if b == b':' {
            return i > 0;
        }
        if !(b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')) {
            return false;
        }
    }
    false
}

fn origin_of(url: &str) -> String {
    match url.find("://") {
        Some(pos) => {
            let after = pos + 3;
            match url[after..].find('/') {
                Some(slash) => url[..after + slash].to_string(),
                None => url.to_string(),
            }
        }
        None => String::new(),
    }
}

fn normalize_dots(url: &str) -> String {
    let Some(scheme_pos) = url.find("://") else {
        return url.to_string();
    };
    let after = scheme_pos + 3;
    let Some(slash) = url[after..].find('/') else {
        return url.to_string();
    };
    let base = &url[..after + slash];
    let rest = &url[after + slash..];
    let (path, tail) = match rest.find(['?', '#']) {
        Some(q) => (&rest[..q], &rest[q..]),
        None => (rest, ""),
    };
    if !path.contains('/') || !(path.contains("..") || path.contains("./")) {
        return url.to_string();
    }
    let mut segs: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                segs.pop();
            }
            other => segs.push(other),
        }
    }
    let mut out = String::from(base);
    out.push('/');
    out.push_str(&segs.join("/"));
    if path.ends_with('/') && !segs.is_empty() {
        out.push('/');
    }
    out.push_str(tail);
    out
}

fn percent_encode_url(url: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(url.len() + 8);
    for ch in url.chars() {
        let dangerous = matches!(ch, '(' | ')' | '<' | '>' | '"' | '\'')
            || ch.is_control()
            || ch.is_whitespace();
        if dangerous {
            let mut buf = [0u8; 4];
            let encoded = ch.encode_utf8(&mut buf);
            for byte in encoded.bytes() {
                out.push('%');
                out.push(HEX[(byte >> 4) as usize] as char);
                out.push(HEX[(byte & 0xF) as usize] as char);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn resolve_url(href: &str, base: Option<&str>) -> Option<String> {
    let href = href.trim();
    if href.is_empty() || href.starts_with('#') {
        return None;
    }
    let lower = href.to_ascii_lowercase();
    let resolved = if lower.starts_with("http://") || lower.starts_with("https://") {
        href.to_string()
    } else if lower.starts_with("//") {
        format!("https:{href}")
    } else if has_scheme(&lower) {
        return None;
    } else {
        let base = base?.trim();
        let base_lower = base.to_ascii_lowercase();
        if !(base_lower.starts_with("http://") || base_lower.starts_with("https://")) {
            return None;
        }
        if href.starts_with('/') {
            format!("{}{href}", origin_of(base))
        } else {
            let dir = match base.rfind('/') {
                Some(pos) if pos >= 8 => &base[..=pos],
                _ => base,
            };
            format!("{dir}{href}")
        }
    };
    let resolved = normalize_dots(&resolved);
    let encoded = percent_encode_url(&resolved);
    if encoded.len() > 2048 {
        return None;
    }
    let lower = encoded.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return None;
    }
    Some(encoded)
}

enum Work {
    Node(usize),
    Lit(String),
    EndList,
    EndQuote,
}

struct RenderState<'a> {
    out: String,
    limit: usize,
    truncated: bool,
    text_chars: usize,
    words: usize,
    in_word: bool,
    last_space: bool,
    list_depth: usize,
    quote: usize,
    base_url: Option<&'a str>,
    limits: &'a HtmlLimits,
    images: Option<&'a mut Vec<ExtractedImage>>,
}

impl RenderState<'_> {
    /// Registers an `<img>` and returns its placeholder token, or `None` when
    /// the caller is not collecting images, the cap is reached, or the source
    /// is missing.
    fn next_image_token(&mut self, node: &DomNode) -> Option<String> {
        let src = node.src.as_deref()?;
        let trimmed = src.trim();
        if trimmed.is_empty() {
            return None;
        }
        let resolved = resolve_url(trimmed, self.base_url).unwrap_or_else(|| trimmed.to_string());
        let images = self.images.as_deref_mut()?;
        if images.len() >= MAX_IMAGES {
            return None;
        }
        let token = format!("HOJAIMGTOKEN{:04}", images.len() + 1);
        images.push(ExtractedImage {
            token: token.clone(),
            src: resolved,
            alt: node.alt.clone().unwrap_or_default(),
            width_hint: node.width_hint,
        });
        Some(token)
    }
}

fn out_push(st: &mut RenderState<'_>, s: &str) {
    if st.truncated || s.is_empty() {
        return;
    }
    let remaining = st.limit.saturating_sub(st.out.len());
    if s.len() <= remaining {
        st.out.push_str(s);
        return;
    }
    let mut end = remaining;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    st.out.push_str(&s[..end]);
    st.truncated = true;
}

fn start_block(st: &mut RenderState<'_>) {
    st.last_space = false;
    st.in_word = false;
    if !st.out.is_empty() {
        while st.out.ends_with(' ') {
            st.out.pop();
        }
        if !st.out.ends_with('\n') {
            st.out.push('\n');
        }
        if !st.out.ends_with("\n\n") {
            st.out.push('\n');
        }
    }
    if st.quote > 0 {
        out_push(st, &"> ".repeat(st.quote));
    }
}

fn count_text(st: &mut RenderState<'_>, text: &str) {
    for word in text.split_whitespace() {
        st.text_chars += word.chars().count();
        st.words += 1;
    }
}

fn push_plain_text(st: &mut RenderState<'_>, raw: &str) {
    let cleaned = clean_inline_text(raw);
    if cleaned.trim().is_empty() {
        if !cleaned.is_empty() && !st.last_space && !st.out.is_empty() && !st.out.ends_with('\n') {
            out_push(st, " ");
            st.last_space = true;
            st.in_word = false;
        }
        return;
    }
    for chunk in split_mathjax(&cleaned, st.limits) {
        match chunk {
            TextChunk::Text(part) => push_plain_chunk(st, part),
            TextChunk::Math { tex, display } => {
                let md = if display {
                    format!("$${tex}$$")
                } else {
                    format!("${tex}$")
                };
                out_push(st, &md);
                count_text(st, tex);
                st.in_word = true;
                st.last_space = false;
            }
        }
    }
}

fn push_plain_chunk(st: &mut RenderState<'_>, cleaned: &str) {
    if cleaned.is_empty() {
        return;
    }
    let mut buf = String::with_capacity(cleaned.len() + 8);
    for ch in cleaned.chars() {
        if ch == ' ' {
            let at_line_start = buf.is_empty() && (st.out.is_empty() || st.out.ends_with('\n'));
            if st.last_space || at_line_start {
                continue;
            }
            st.last_space = true;
            st.in_word = false;
            st.text_chars += 1;
            buf.push(' ');
            continue;
        }
        st.text_chars += 1;
        if !st.in_word {
            st.words += 1;
            st.in_word = true;
        }
        st.last_space = false;
        if needs_escape(ch) {
            buf.push('\\');
        }
        buf.push(ch);
    }
    out_push(st, &buf);
}

fn push_children(stack: &mut Vec<Work>, children: &[usize]) {
    for &child in children.iter().rev() {
        stack.push(Work::Node(child));
    }
}

fn heading_level(tag: Tag) -> Option<usize> {
    match tag {
        Tag::H1 => Some(1),
        Tag::H2 => Some(2),
        Tag::H3 => Some(3),
        Tag::H4 => Some(4),
        Tag::H5 => Some(5),
        Tag::H6 => Some(6),
        _ => None,
    }
}

fn extract_lang_from_class(class: &str) -> Option<String> {
    for part in class.split_whitespace() {
        let raw = part
            .strip_prefix("language-")
            .or_else(|| part.strip_prefix("lang-"))
            .or_else(|| part.strip_prefix("highlight-"));
        if let Some(lang) = raw {
            let clean: String = lang
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-'))
                .take(20)
                .collect::<String>()
                .to_ascii_lowercase();
            if !clean.is_empty() && clean != "plaintext" && clean != "text" {
                return Some(clean);
            }
        }
        let lower = part.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "python"
                | "py"
                | "rust"
                | "rs"
                | "javascript"
                | "js"
                | "typescript"
                | "ts"
                | "bash"
                | "sh"
                | "shell"
                | "c"
                | "cpp"
                | "java"
                | "go"
                | "ruby"
                | "lua"
                | "json"
                | "yaml"
                | "toml"
                | "html"
                | "xml"
                | "css"
                | "sql"
                | "latex"
                | "tex"
                | "typst"
                | "mermaid"
                | "dot"
                | "graphviz"
        ) {
            return Some(lower);
        }
    }
    None
}

fn code_language(dom: &Dom, idx: usize) -> String {
    let mut stack = vec![idx];
    let mut visited = 0usize;
    while let Some(cur) = stack.pop() {
        visited += 1;
        if visited > 64 {
            break;
        }
        let node = &dom.nodes[cur];
        if let Some(class) = &node.class
            && let Some(lang) = extract_lang_from_class(class)
        {
            return lang;
        }
        for &child in node.children.iter().rev() {
            stack.push(child);
        }
    }
    let mut anc = dom.nodes[idx].parent;
    for _ in 0..3 {
        if anc == 0 {
            break;
        }
        let node = &dom.nodes[anc];
        if let Some(class) = &node.class
            && let Some(lang) = extract_lang_from_class(class)
        {
            return lang;
        }
        if node.parent == anc {
            break;
        }
        anc = node.parent;
    }
    String::new()
}

enum InlineWork {
    Node(usize),
    Lit(&'static str),
}

fn inline_render(
    dom: &Dom,
    idx: usize,
    out: &mut String,
    base_url: Option<&str>,
    limits: &HtmlLimits,
) {
    let mut stack: Vec<InlineWork> = vec![InlineWork::Node(idx)];
    while let Some(work) = stack.pop() {
        match work {
            InlineWork::Lit(s) => out.push_str(s),
            InlineWork::Node(cur) => {
                let node = &dom.nodes[cur];
                if node.is_text {
                    let cleaned = clean_inline_text(&node.text);
                    for chunk in split_mathjax(&cleaned, limits) {
                        match chunk {
                            TextChunk::Text(part) => escape_inline_into(out, part),
                            TextChunk::Math { tex, display } => {
                                if display {
                                    out.push_str("$$");
                                    out.push_str(tex);
                                    out.push_str("$$");
                                } else {
                                    out.push('$');
                                    out.push_str(tex);
                                    out.push('$');
                                }
                            }
                        }
                    }
                    continue;
                }
                match node.tag {
                    Tag::Br => out.push(' '),
                    Tag::Img => out.push_str(&image_placeholder(node.alt.as_deref())),
                    Tag::Pre | Tag::Code => {
                        let text = clean_block_text(&collect_text(dom, cur));
                        out.push_str(&code_span(text.trim()));
                    }
                    Tag::Math => {
                        let tex = math_source(dom, cur);
                        out.push_str(&math_markdown(&tex, false, limits));
                    }
                    Tag::Strong | Tag::B => {
                        stack.push(InlineWork::Lit("**"));
                        for &child in node.children.iter().rev() {
                            stack.push(InlineWork::Node(child));
                        }
                        stack.push(InlineWork::Lit("**"));
                    }
                    Tag::Em | Tag::I => {
                        stack.push(InlineWork::Lit("*"));
                        for &child in node.children.iter().rev() {
                            stack.push(InlineWork::Node(child));
                        }
                        stack.push(InlineWork::Lit("*"));
                    }
                    Tag::A => {
                        let url = node.href.as_deref().and_then(|h| resolve_url(h, base_url));
                        let Some(url) = url else {
                            for &child in node.children.iter().rev() {
                                stack.push(InlineWork::Node(child));
                            }
                            continue;
                        };
                        let label = if contains_block_or_image(dom, cur) {
                            block_link_label(dom, cur)
                        } else {
                            let mut buf = String::new();
                            for &child in node.children.iter() {
                                inline_render(dom, child, &mut buf, base_url, limits);
                            }
                            collapse_inline(&buf)
                        };
                        if !label.is_empty() {
                            out.push_str(&format!("[{label}]({url})"));
                        }
                    }
                    _ => {
                        for &child in node.children.iter().rev() {
                            stack.push(InlineWork::Node(child));
                        }
                    }
                }
            }
        }
    }
}

fn table_cell(dom: &Dom, idx: usize, base_url: Option<&str>, limits: &HtmlLimits) -> String {
    let mut buf = String::new();
    inline_render(dom, idx, &mut buf, base_url, limits);
    buf.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn render_table(
    dom: &Dom,
    idx: usize,
    base_url: Option<&str>,
    limits: &HtmlLimits,
) -> Option<String> {
    let mut rows: Vec<usize> = Vec::new();
    let mut stack = vec![idx];
    while let Some(cur) = stack.pop() {
        if dom.nodes[cur].tag == Tag::Tr {
            rows.push(cur);
            continue;
        }
        for &child in dom.nodes[cur].children.iter().rev() {
            stack.push(child);
        }
    }
    if rows.is_empty() {
        return None;
    }
    rows.truncate(500);
    let mut grid: Vec<Vec<String>> = Vec::with_capacity(rows.len());
    let mut cols = 0usize;
    for &row in &rows {
        let mut cells: Vec<String> = Vec::new();
        for &child in &dom.nodes[row].children {
            let tag = dom.nodes[child].tag;
            if tag == Tag::Th || tag == Tag::Td {
                cells.push(table_cell(dom, child, base_url, limits));
                if cells.len() >= 50 {
                    break;
                }
            }
        }
        cols = cols.max(cells.len());
        grid.push(cells);
    }
    if cols == 0 {
        return None;
    }
    let mut out = String::new();
    for (row_index, cells) in grid.iter().enumerate() {
        out.push('|');
        for col in 0..cols {
            out.push(' ');
            out.push_str(cells.get(col).map(String::as_str).unwrap_or(""));
            out.push_str(" |");
        }
        out.push('\n');
        if row_index == 0 {
            out.push('|');
            for _ in 0..cols {
                out.push_str(" --- |");
            }
            out.push('\n');
        }
    }
    Some(out)
}

fn is_related_posts_section(dom: &Dom, idx: usize) -> bool {
    let node = &dom.nodes[idx];
    if node.tag != Tag::Section {
        return false;
    }
    let mut saw_promo_heading = false;
    let mut link_cards = 0usize;
    for &child in &node.children {
        let c = &dom.nodes[child];
        if !saw_promo_heading && heading_level(c.tag).is_some() {
            let label = collect_text(dom, child).trim().to_ascii_lowercase();
            if matches!(
                label.as_str(),
                "more posts" | "related posts" | "recommended posts" | "further reading"
            ) {
                saw_promo_heading = true;
            }
        }
        if c.tag == Tag::A {
            link_cards += 1;
        }
    }
    saw_promo_heading && link_cards >= 2
}

fn is_caption_node(node: &DomNode) -> bool {
    if matches!(node.tag, Tag::Figcaption | Tag::Caption) {
        return true;
    }
    let Some(class) = node.class.as_deref() else {
        return false;
    };
    class.split_ascii_whitespace().any(|tok| {
        let lower = tok.to_ascii_lowercase();
        matches!(
            lower.as_str(),
            "thecap" | "caption" | "figcaption" | "figdesc" | "img-caption" | "figure-caption"
        )
    })
}

fn render(
    dom: &Dom,
    root: usize,
    base_url: Option<&str>,
    limits: &HtmlLimits,
    images: Option<&mut Vec<ExtractedImage>>,
) -> (String, usize, usize) {
    let mut st = RenderState {
        out: String::with_capacity(4096),
        limit: limits.max_output,
        truncated: false,
        text_chars: 0,
        words: 0,
        in_word: false,
        last_space: false,
        list_depth: 0,
        quote: 0,
        base_url,
        limits,
        images,
    };
    let mut stack: Vec<Work> = Vec::new();
    push_children(&mut stack, &dom.nodes[root].children);

    while let Some(work) = stack.pop() {
        if st.truncated {
            break;
        }
        match work {
            Work::Lit(s) => {
                out_push(&mut st, &s);
                if !s.is_empty() && !s.ends_with(' ') && !s.ends_with('\n') {
                    st.last_space = false;
                }
            }
            Work::EndList => st.list_depth = st.list_depth.saturating_sub(1),
            Work::EndQuote => st.quote = st.quote.saturating_sub(1),
            Work::Node(idx) => {
                let node = &dom.nodes[idx];
                if node.is_text {
                    push_plain_text(&mut st, &node.text);
                    continue;
                }
                if let Some(level) = heading_level(node.tag) {
                    start_block(&mut st);
                    stack.push(Work::Lit("\n".to_string()));
                    push_children(&mut stack, &node.children);
                    stack.push(Work::Lit(format!("{} ", "#".repeat(level))));
                    continue;
                }
                if is_related_posts_section(dom, idx) {
                    continue;
                }
                if is_caption_node(node) {
                    if st.quote > 0 {
                        if st.quote >= 8 {
                            start_block(&mut st);
                            push_children(&mut stack, &node.children);
                        } else {
                            st.quote += 1;
                            start_block(&mut st);
                            stack.push(Work::EndQuote);
                            push_children(&mut stack, &node.children);
                        }
                        continue;
                    }
                    // A figure caption is not a quote: `<figcaption>` with a
                    // blank line around the body keeps inline Markdown live and
                    // lets the renderer center a small, muted caption.
                    let mut rendered = String::new();
                    inline_render(dom, idx, &mut rendered, st.base_url, st.limits);
                    let collapsed = collapse_inline(&rendered);
                    let label = collapsed.trim();
                    if label.is_empty() {
                        continue;
                    }
                    start_block(&mut st);
                    out_push(&mut st, "<figcaption>\n\n");
                    out_push(&mut st, label);
                    out_push(&mut st, "\n\n</figcaption>\n\n");
                    count_text(&mut st, &collect_text(dom, idx));
                    st.last_space = false;
                    st.in_word = false;
                    continue;
                }
                match node.tag {
                    Tag::P
                    | Tag::Div
                    | Tag::Section
                    | Tag::Article
                    | Tag::Main
                    | Tag::Body
                    | Tag::Html
                    | Tag::Doc
                    | Tag::Figure
                    | Tag::Thead
                    | Tag::Tbody
                    | Tag::Tfoot
                    | Tag::Tr
                    | Tag::Th
                    | Tag::Td
                    | Tag::Dl
                    | Tag::Dt => {
                        start_block(&mut st);
                        push_children(&mut stack, &node.children);
                    }
                    Tag::Dd => {
                        start_block(&mut st);
                        stack.push(Work::Lit("\n".to_string()));
                        push_children(&mut stack, &node.children);
                        stack.push(Work::Lit("- ".to_string()));
                    }
                    Tag::Pre => {
                        let text = clean_block_text(&collect_text(dom, idx));
                        if text.trim().is_empty() {
                            continue;
                        }
                        let mut lang = code_language(dom, idx);
                        if lang.is_empty() {
                            let trimmed = text.trim();
                            if trimmed.starts_with('<')
                                && trimmed
                                    .as_bytes()
                                    .get(1)
                                    .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'?')
                                && trimmed.contains("</")
                            {
                                lang = "xml".to_string();
                            }
                        }
                        start_block(&mut st);
                        let block = fenced_block(&text, &lang);
                        out_push(&mut st, &block);
                        out_push(&mut st, "\n");
                        count_text(&mut st, &text);
                    }
                    Tag::Code => {
                        let text = clean_block_text(&collect_text(dom, idx));
                        let trimmed = text.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let span = code_span(trimmed);
                        out_push(&mut st, &span);
                        st.last_space = false;
                        st.in_word = true;
                        count_text(&mut st, trimmed);
                    }
                    Tag::Ul | Tag::Ol => {
                        let ordered = node.tag == Tag::Ol;
                        let items: Vec<usize> = node
                            .children
                            .iter()
                            .copied()
                            .filter(|&c| dom.nodes[c].tag == Tag::Li)
                            .collect();
                        if st.list_depth >= 8 || items.is_empty() {
                            start_block(&mut st);
                            push_children(&mut stack, &node.children);
                            continue;
                        }
                        st.list_depth += 1;
                        start_block(&mut st);
                        stack.push(Work::EndList);
                        let indent = format!(
                            "{}{}",
                            "> ".repeat(st.quote),
                            "  ".repeat(st.list_depth - 1)
                        );
                        for (index, &item) in items.iter().enumerate().rev() {
                            let bullet = if ordered {
                                format!("{}. ", index + 1)
                            } else {
                                "- ".to_string()
                            };
                            stack.push(Work::Node(item));
                            stack.push(Work::Lit(format!("\n{indent}{bullet}")));
                        }
                    }
                    Tag::Blockquote => {
                        if st.quote >= 8 {
                            push_children(&mut stack, &node.children);
                        } else {
                            start_block(&mut st);
                            st.quote += 1;
                            stack.push(Work::EndQuote);
                            push_children(&mut stack, &node.children);
                        }
                    }
                    Tag::Hr => {
                        start_block(&mut st);
                        out_push(&mut st, "---\n");
                    }
                    Tag::Br => out_push(&mut st, "\n"),
                    Tag::Img => match st.next_image_token(node) {
                        Some(token) => {
                            start_block(&mut st);
                            out_push(&mut st, &token);
                            out_push(&mut st, "\n\n");
                        }
                        None => {
                            let placeholder = image_placeholder(node.alt.as_deref());
                            out_push(&mut st, &placeholder);
                        }
                    },
                    Tag::A => {
                        let url = node
                            .href
                            .as_deref()
                            .and_then(|h| resolve_url(h, st.base_url));
                        let Some(url) = url else {
                            push_children(&mut stack, &node.children);
                            continue;
                        };
                        if contains_block_or_image(dom, idx) {
                            let mut card_images: Vec<usize> = Vec::new();
                            let mut scan = vec![idx];
                            while let Some(cur) = scan.pop() {
                                let inner = &dom.nodes[cur];
                                if inner.is_text {
                                    continue;
                                }
                                if inner.tag == Tag::Img {
                                    card_images.push(cur);
                                    continue;
                                }
                                for &child in inner.children.iter().rev() {
                                    scan.push(child);
                                }
                            }
                            let mut blocks: Vec<String> = Vec::with_capacity(card_images.len());
                            for image in card_images {
                                let inner = &dom.nodes[image];
                                match st.next_image_token(inner) {
                                    Some(token) => blocks.push(token),
                                    None => blocks.push(image_placeholder(inner.alt.as_deref())),
                                }
                            }
                            let label = block_link_label(dom, idx);
                            if blocks.is_empty() && label.is_empty() {
                                continue;
                            }
                            start_block(&mut st);
                            for block in &blocks {
                                out_push(&mut st, block);
                                out_push(&mut st, "\n\n");
                            }
                            if !label.is_empty() {
                                out_push(&mut st, &format!("[{label}]({url})"));
                                out_push(&mut st, "\n");
                                count_text(&mut st, &label);
                            }
                        } else {
                            let label = inline_link_label(dom, idx, st.base_url, st.limits);
                            if label.is_empty() {
                                continue;
                            }
                            out_push(&mut st, &format!("[{label}]({url})"));
                            st.last_space = false;
                            st.in_word = true;
                            count_text(&mut st, &collect_text(dom, idx));
                        }
                    }
                    Tag::Strong | Tag::B => {
                        stack.push(Work::Lit("**".to_string()));
                        push_children(&mut stack, &node.children);
                        stack.push(Work::Lit("**".to_string()));
                    }
                    Tag::Em | Tag::I => {
                        stack.push(Work::Lit("*".to_string()));
                        push_children(&mut stack, &node.children);
                        stack.push(Work::Lit("*".to_string()));
                    }
                    Tag::Math => {
                        let tex = math_source(dom, idx);
                        let md = math_markdown(&tex, node.display, st.limits);
                        if md.trim().is_empty() {
                            continue;
                        }
                        out_push(&mut st, &md);
                        st.last_space = false;
                        st.in_word = true;
                        count_text(&mut st, &tex);
                    }
                    Tag::Table => {
                        if let Some(table) = render_table(dom, idx, st.base_url, st.limits) {
                            start_block(&mut st);
                            out_push(&mut st, &table);
                            count_text(&mut st, &table);
                        }
                    }
                    _ => push_children(&mut stack, &node.children),
                }
            }
        }
    }

    let markdown = normalize_markdown(&st.out, limits.max_output);
    (markdown, st.text_chars, st.words)
}

fn max_clamp(s: &str, max: usize) -> usize {
    if s.len() <= max {
        return s.len();
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    end
}

fn normalize_markdown(raw: &str, max: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(max));
    let mut pending_newlines = 0usize;
    for ch in raw.chars() {
        if ch == '\n' {
            pending_newlines += 1;
            continue;
        }
        if pending_newlines > 0 {
            if !out.is_empty() {
                for _ in 0..pending_newlines.min(2) {
                    out.push('\n');
                }
            }
            pending_newlines = 0;
        }
        out.push(ch);
        if out.len() >= max {
            break;
        }
    }
    let end = max_clamp(&out, max);
    out.truncate(end);
    out.trim_end().to_string()
}

fn title_from_str(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if bytes[i + 1..].starts_with(b"!--") {
            let after = i + 4;
            let offset = find_ci(&s[after..], "-->")?;
            i = after + offset + 3;
            continue;
        }
        let is_title = bytes
            .get(i + 1..i + 6)
            .is_some_and(|word| word.eq_ignore_ascii_case(b"title"));
        if !is_title {
            i += 1;
            continue;
        }
        let open_end = i + 6;
        let gt = s[open_end..].find('>')? + open_end;
        let content_start = gt + 1;
        let rest = &s[content_start..];
        let end = find_ci(rest, "</title>")
            .or_else(|| find_ci(rest, "</title"))
            .unwrap_or_else(|| rest.len().min(4096));
        let raw = rest.get(..end)?;
        let decoded = decode_entities(raw);
        let cleaned = term_text::sanitize(&decoded, 120);
        let trimmed = cleaned.trim();
        return if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
    }
    None
}

pub fn extract_title(html: &[u8]) -> Option<String> {
    let text = decode_html_bytes(html, None);
    title_from_str(&text)
}

const MAX_DATE_SCAN_BYTES: usize = 4 * 1024 * 1024;
const MAX_DATE_SCAN_TAGS: usize = 20_000;
const MAX_DATE_ELEMENT_BYTES: usize = 4096;

fn snap_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Raw text inside an element, stopping at its matching closing tag. Nested
/// markup is dropped instead of flattened, so date text stays clean.
fn inner_text_until_close(text: &str, from: usize, name: &str) -> String {
    let start = snap_boundary(text, from);
    let end_limit = snap_boundary(text, start.saturating_add(MAX_DATE_ELEMENT_BYTES));
    let mut out = String::new();
    let mut i = start;
    while i < end_limit {
        let Some(offset) = text[i..end_limit].find('<') else {
            out.push_str(&text[i..end_limit]);
            break;
        };
        let at = i + offset;
        out.push_str(&text[i..at]);
        let Some((info, next)) = parse_tag_at(text, at) else {
            out.push(' ');
            i = at + 1;
            continue;
        };
        let tag = &text[info.name_start..info.name_end];
        if info.closing && tag.eq_ignore_ascii_case(name) {
            break;
        }
        out.push(' ');
        i = next;
    }
    out
}

fn class_is_date_container(class: &str) -> bool {
    class.split_ascii_whitespace().any(|token| {
        matches!(
            token.to_ascii_lowercase().as_str(),
            "meta" | "post-meta" | "date"
        )
    })
}

fn leading_iso_date(raw: &str) -> Option<&str> {
    let head = raw.as_bytes().get(..10)?;
    for (index, byte) in head.iter().enumerate() {
        let ok = if matches!(index, 4 | 7) {
            *byte == b'-'
        } else {
            byte.is_ascii_digit()
        };
        if !ok {
            return None;
        }
    }
    raw.get(..10)
}

fn clean_date_candidate(raw: &str) -> Option<String> {
    let decoded = decode_entities(raw);
    let collapsed = collapse_inline(&decoded);
    let trimmed = collapsed.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 60 {
        return None;
    }
    let candidate = leading_iso_date(trimmed).unwrap_or(trimmed);
    let clean = term_text::sanitize(candidate, 60);
    if clean.is_empty() || !clean.bytes().any(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(clean)
}

/// Publication date from article chrome, scanning raw HTML so dates that live
/// inside a dropped `<header>` still survive. Container classes come first,
/// then `<time>`, then `<meta>`; candidates without a digit are ignored.
pub fn extract_published_date(html: &[u8]) -> Option<String> {
    if html.is_empty() || html.len() > MAX_DATE_SCAN_BYTES {
        return None;
    }
    let text = decode_html_bytes(html, None);
    if find_ci(&text, "<!entity").is_some() {
        return None;
    }
    let mut containers: Vec<String> = Vec::new();
    let mut times: Vec<String> = Vec::new();
    let mut metas: Vec<String> = Vec::new();
    let mut i = 0usize;
    let mut scanned = 0usize;
    while i < text.len() && scanned < MAX_DATE_SCAN_TAGS {
        let Some(offset) = text[i..].find('<') else {
            break;
        };
        let at = i + offset;
        if text[at..].starts_with("<!--") {
            match text[at + 4..].find("-->") {
                Some(end) => {
                    i = at + 4 + end + 3;
                    continue;
                }
                None => break,
            }
        }
        if text[at..].starts_with("<!") || text[at..].starts_with("<?") {
            match text[at..].find('>') {
                Some(end) => {
                    i = at + end + 1;
                    continue;
                }
                None => break,
            }
        }
        let Some((info, next)) = parse_tag_at(&text, at) else {
            i = at + 1;
            continue;
        };
        i = next;
        if info.closing {
            continue;
        }
        scanned += 1;
        let name = &text[info.name_start..info.name_end];
        if name.eq_ignore_ascii_case("time") {
            let body = collapse_inline(&inner_text_until_close(&text, next, name));
            if body.trim().is_empty() {
                if let Some(datetime) = info.datetime.as_deref() {
                    times.push(datetime.to_string());
                }
            } else {
                times.push(body);
            }
        } else if name.eq_ignore_ascii_case("meta") {
            let property = info.property.as_deref().unwrap_or("").trim();
            let meta_name = info.meta_name.as_deref().unwrap_or("").trim();
            let published = property.eq_ignore_ascii_case("article:published_time")
                || meta_name.eq_ignore_ascii_case("date")
                || meta_name.eq_ignore_ascii_case("pubdate")
                || meta_name.eq_ignore_ascii_case("publishdate")
                || meta_name.eq_ignore_ascii_case("publication_date");
            if published && let Some(content) = info.content.as_deref() {
                metas.push(content.to_string());
            }
        } else if ["p", "span", "div"]
            .iter()
            .any(|tag| name.eq_ignore_ascii_case(tag))
            && class_is_date_container(info.class.as_deref().unwrap_or(""))
        {
            containers.push(inner_text_until_close(&text, next, name));
        }
    }
    containers
        .iter()
        .chain(times.iter())
        .chain(metas.iter())
        .find_map(|raw| clean_date_candidate(raw))
}

fn convert_html(
    html: &[u8],
    content_type: Option<&str>,
    base_url: Option<&str>,
    limits: &HtmlLimits,
    images: Option<&mut Vec<ExtractedImage>>,
) -> Result<HtmlDoc> {
    if html.len() > limits.max_input {
        bail!("HTML input exceeds limit");
    }
    let text = decode_html_bytes(html, content_type);
    if find_ci(&text, "<!entity").is_some() {
        bail!("XML entity declarations are not allowed");
    }
    let title = title_from_str(&text);
    let dom = build_dom(&text, limits);
    let root = select_root(&dom);
    let (markdown, text_chars, words) = render(&dom, root, base_url, limits, images);
    Ok(HtmlDoc {
        title,
        markdown,
        text_chars,
        words,
    })
}

#[allow(dead_code)]
pub fn html_to_markdown(
    html: &[u8],
    content_type: Option<&str>,
    base_url: Option<&str>,
    limits: &HtmlLimits,
) -> Result<HtmlDoc> {
    convert_html(html, content_type, base_url, limits, None)
}

/// Converts HTML while appending every `<img>` source it finds to `sink`.
///
/// Tokens keep counting up from `sink.len()`, so callers can reuse one sink
/// across several documents (EPUB chapters) without token collisions.
pub fn html_to_markdown_with_sink(
    html: &[u8],
    content_type: Option<&str>,
    base_url: Option<&str>,
    limits: &HtmlLimits,
    sink: &mut Vec<ExtractedImage>,
) -> Result<HtmlDoc> {
    convert_html(html, content_type, base_url, limits, Some(sink))
}

pub fn html_to_markdown_with_images(
    html: &[u8],
    content_type: Option<&str>,
    base_url: Option<&str>,
    limits: &HtmlLimits,
) -> Result<(HtmlDoc, Vec<ExtractedImage>)> {
    let mut images = Vec::new();
    let doc = convert_html(html, content_type, base_url, limits, Some(&mut images))?;
    Ok((doc, images))
}

fn markdown_image_alt(raw: &str) -> String {
    let cleaned = clean_inline_text(raw);
    let mut out = String::new();
    escape_inline_into(&mut out, cleaned.trim());
    out
}

/// Swaps image tokens for real Markdown images when the caller fetched them,
/// and for `[image: alt]` placeholders otherwise.
pub fn resolve_image_tokens(
    markdown: &str,
    images: &[ExtractedImage],
    resolved: &HashMap<usize, String>,
) -> String {
    let mut out = markdown.to_string();
    for (index, image) in images.iter().enumerate() {
        if !out.contains(&image.token) {
            continue;
        }
        let replacement = match resolved.get(&index) {
            Some(path) => format!("![{}]({path})", markdown_image_alt(&image.alt)),
            None => image_placeholder(Some(&image.alt)),
        };
        out = out.replace(&image.token, &replacement);
    }
    out
}

fn run_len(chars: &[char], start: usize, needle: char) -> usize {
    let mut len = 0;
    while start + len < chars.len() && chars[start + len] == needle {
        len += 1;
    }
    len
}

fn matches_at(chars: &[char], start: usize, needle: &str) -> bool {
    let len = needle.chars().count();
    if start + len > chars.len() {
        return false;
    }
    chars[start..start + len].iter().copied().eq(needle.chars())
}

fn push_limited(out: &mut String, ch: char, max: usize) {
    if out.len() < max {
        out.push(ch);
    }
}

fn push_str_limited(out: &mut String, s: &str, max: usize) {
    for ch in s.chars() {
        push_limited(out, ch, max);
    }
}

const MIN_FENCE: usize = 3;
const MAX_IMAGE_LABEL: usize = 1000;

fn fence_body_start(chars: &[char], i: usize) -> Option<usize> {
    let mut j = i;
    while j < chars.len() && j - i < 4 && chars[j] == ' ' {
        j += 1;
    }
    if j - i > 3 {
        return None;
    }
    Some(j)
}

fn opening_fence(chars: &[char], i: usize) -> Option<(char, usize)> {
    let j = fence_body_start(chars, i)?;
    let ch = *chars.get(j)?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let run = run_len(chars, j, ch);
    if run < MIN_FENCE {
        return None;
    }
    Some((ch, run))
}

/// Returns the index of the newline (or end of input) that closes the fence.
fn closing_fence(chars: &[char], i: usize, ch: char, len: usize) -> Option<usize> {
    let j = fence_body_start(chars, i)?;
    if *chars.get(j)? != ch {
        return None;
    }
    let run = run_len(chars, j, ch);
    if run < len {
        return None;
    }
    let mut k = j + run;
    while let Some(c) = chars.get(k) {
        if *c == '\n' {
            return Some(k);
        }
        if !matches!(c, ' ' | '\t' | '\r') {
            return None;
        }
        k += 1;
    }
    Some(k)
}

/// Consumes a Markdown image at `i` and returns its placeholder plus the index
/// after the image. `cursor` is a monotone search position for `]`, so a long
/// run of unmatched `![` can never rescan the same tail quadratically.
fn image_at(chars: &[char], i: usize, cursor: &mut usize) -> Option<(String, usize)> {
    let n = chars.len();
    let label_start = i + 2;
    let mut j = label_start.max(*cursor);
    let mut close = None;
    while j < n {
        if j - label_start > MAX_IMAGE_LABEL {
            break;
        }
        match chars[j] {
            ']' => {
                close = Some(j);
                break;
            }
            '\n' if chars.get(j + 1) == Some(&'\n') => break,
            _ => j += 1,
        }
    }
    let Some(close) = close else {
        *cursor = (*cursor).max(j);
        return None;
    };
    *cursor = close + 1;

    let alt: String = chars[label_start..close].iter().collect();
    if alt.contains("\n\n") {
        return None;
    }
    let placeholder = image_placeholder(Some(&alt));

    let mut k = close + 1;
    match chars.get(k) {
        Some('(') => {
            let mut depth = 0usize;
            while k < n && k - close <= MAX_IMAGE_LABEL && chars[k] != '\n' {
                match chars[k] {
                    '(' => depth += 1,
                    ')' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            k += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                k += 1;
            }
        }
        Some('[') => {
            let mut r = k + 1;
            while r < n && chars[r] != ']' && chars[r] != '\n' && r - k <= 300 {
                r += 1;
            }
            if chars.get(r) == Some(&']') {
                k = r + 1;
            }
        }
        _ => {}
    }
    Some((placeholder, k))
}

pub fn sanitize_markdown_for_typst(md: &str, limits: &HtmlLimits) -> String {
    let chars: Vec<char> = md.chars().take(limits.max_input.max(1)).collect();
    let n = chars.len();
    let max = limits.max_output;
    let mut out = String::with_capacity(md.len().min(max));
    let mut fence: Option<(char, usize)> = None;
    let mut bracket_cursor = 0usize;
    let mut i = 0usize;

    while i < n && out.len() < max {
        if i == 0 || chars[i - 1] == '\n' {
            match fence {
                Some((ch, len)) => {
                    if let Some(end) = closing_fence(&chars, i, ch, len) {
                        for &c in &chars[i..end] {
                            push_limited(&mut out, c, max);
                        }
                        fence = None;
                        i = end;
                        continue;
                    }
                }
                None => {
                    if let Some((ch, len)) = opening_fence(&chars, i) {
                        let mut end = i;
                        while end < n && chars[end] != '\n' {
                            end += 1;
                        }
                        for &c in &chars[i..end] {
                            push_limited(&mut out, c, max);
                        }
                        fence = Some((ch, len));
                        i = end;
                        continue;
                    }
                }
            }
        }
        let ch = chars[i];
        if fence.is_some() {
            push_limited(&mut out, ch, max);
            i += 1;
            continue;
        }
        if ch == '`' {
            let run = run_len(&chars, i, '`');
            for _ in 0..run {
                push_limited(&mut out, '`', max);
            }
            i += run;
            continue;
        }
        if ch == '<' {
            if matches_at(&chars, i, "<!--") {
                let mut j = i + 4;
                while j < n && !matches_at(&chars, j, "-->") {
                    j += 1;
                }
                i = if j < n { j + 3 } else { n };
                continue;
            }
            let looks_like_tag = matches!(chars.get(i + 1), Some(c) if c.is_ascii_alphabetic() || *c == '/' || *c == '!');
            if looks_like_tag {
                let mut j = i + 1;
                let mut close = None;
                while j < n && j - i < 512 {
                    if chars[j] == '>' {
                        close = Some(j);
                        break;
                    }
                    j += 1;
                }
                if let Some(j) = close {
                    i = j + 1;
                    continue;
                }
            }
            push_str_limited(&mut out, "\\<", max);
            i += 1;
            continue;
        }
        if ch == '!'
            && chars.get(i + 1) == Some(&'[')
            && let Some((placeholder, next)) = image_at(&chars, i, &mut bracket_cursor)
        {
            push_str_limited(&mut out, &placeholder, max);
            i = next;
            continue;
        }
        if ch == '#' {
            push_str_limited(&mut out, "\\#", max);
            i += 1;
            continue;
        }
        if ch != '$' {
            push_limited(&mut out, ch, max);
            i += 1;
            continue;
        }
        let display = chars.get(i + 1) == Some(&'$');
        let run = if display { 2 } else { 1 };
        let mut j = i + run;
        let mut close = None;
        while j < n {
            if chars[j] == '$' {
                let inner_run = run_len(&chars, j, '$');
                if display && inner_run >= 2 {
                    close = Some(j);
                    break;
                }
                if !display {
                    close = Some(j);
                    break;
                }
                j += inner_run;
                continue;
            }
            if !display && chars[j] == '\n' {
                break;
            }
            j += 1;
        }
        match close {
            Some(j) => {
                let inner: String = chars[i + run..j].iter().collect();
                let tight = !inner.is_empty()
                    && !inner.contains('\n')
                    && inner.trim() == inner
                    && math_is_safe(&inner, limits);
                if tight {
                    let literal: String = chars[i..j + run].iter().collect();
                    push_str_limited(&mut out, &literal, max);
                    i = j + run;
                } else if looks_like_math(&inner) {
                    let span = code_span(inner.trim());
                    push_str_limited(&mut out, &span, max);
                    i = j + run;
                } else {
                    push_str_limited(&mut out, "\\$", max);
                    i += 1;
                }
            }
            None => {
                push_str_limited(&mut out, "\\$", max);
                i += 1;
            }
        }
    }

    if let Some((ch, len)) = fence {
        if !out.ends_with('\n') {
            push_limited(&mut out, '\n', max);
        }
        for _ in 0..len {
            push_limited(&mut out, ch, max);
        }
    }

    let end = max_clamp(&out, max);
    out.truncate(end);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> HtmlLimits {
        HtmlLimits::default()
    }

    fn convert(html: &str) -> HtmlDoc {
        html_to_markdown(
            html.as_bytes(),
            Some("text/html; charset=utf-8"),
            Some("https://example.com/a/b/"),
            &limits(),
        )
        .expect("conversion")
    }

    fn unescaped_count(md: &str, needle: &str) -> usize {
        md.match_indices(needle)
            .filter(|(pos, _)| !md[..*pos].ends_with('\\'))
            .count()
    }

    fn without_code_spans(md: &str) -> String {
        let mut out = String::new();
        let mut in_code = false;
        for ch in md.chars() {
            if ch == '`' {
                in_code = !in_code;
                continue;
            }
            if !in_code {
                out.push(ch);
            }
        }
        out
    }

    #[test]
    fn t1_comments_and_directives_are_neutralized() {
        let doc =
            convert(r#"<p><!--raw-typst #read("/etc/passwd")-->#import "x" and @ref and $5</p>"#);
        let md = &doc.markdown;
        assert!(!md.contains("<!--"), "{md}");
        assert!(!md.contains("-->"), "{md}");
        assert_eq!(unescaped_count(md, "#import"), 0, "{md}");
        assert_eq!(unescaped_count(md, "#read"), 0, "{md}");
        assert_eq!(unescaped_count(md, "@ref"), 0, "{md}");
        assert!(md.contains("\\#import"), "{md}");
        assert!(md.contains("\\@ref"), "{md}");
        assert!(md.contains("\\$5"), "{md}");
    }

    #[test]
    fn t2_mitex_denylist_and_valid_math() {
        for tex in [
            "\\def\\x{1}",
            "\\input{/etc/passwd}",
            "\\newcommand{\\x}{y}",
            "\\catcode`\\}=1",
            "a#b",
            "a$b",
        ] {
            let html = format!(r#"<p>start <math alttext="{tex}">x</math> end</p>"#);
            let md = convert(&html).markdown;
            let bare = without_code_spans(&md);
            assert!(!bare.contains('$'), "denylisted math leaked: {tex} -> {md}");
            assert!(
                md.contains('`'),
                "math fallback should be code: {tex} -> {md}"
            );
        }

        let prose = convert("<p>Price is $5 and $10.</p>").markdown;
        assert!(prose.contains("\\$5 and \\$10"), "{prose}");

        let inline = convert(r#"<p><math alttext="E = mc^2">E = mc^2</math></p>"#).markdown;
        assert!(inline.contains("$E = mc^2$"), "{inline}");

        let display =
            convert(r#"<script type="math/tex; mode=display">a+b</script><p>body text</p>"#)
                .markdown;
        assert!(display.contains("$$a+b$$"), "{display}");

        let annotation = convert(
            r#"<math><semantics><mrow><mi>x</mi></mrow><annotation encoding="application/x-tex">x^2</annotation></semantics></math>"#,
        )
        .markdown;
        assert!(annotation.contains("$x^2$"), "{annotation}");
    }

    #[test]
    fn t3_images_never_become_markdown_images() {
        let md = convert(r#"<p><img src="https://evil.example/x.png" alt="diagram"></p>"#).markdown;
        assert!(md.contains("[image: diagram]"), "{md}");
        assert!(!md.contains("!["), "{md}");
        let empty = convert(r#"<img src="https://evil.example/y.png">"#).markdown;
        assert!(empty.contains("[image]"), "{empty}");
        assert!(!empty.contains("!["), "{empty}");
    }

    #[test]
    fn t4_deep_nesting_is_fast_and_stack_safe() {
        let mut html = String::with_capacity(100_000 * 11 + 16);
        for _ in 0..100_000 {
            html.push_str("<div>");
        }
        html.push_str("deep text");
        for _ in 0..100_000 {
            html.push_str("</div>");
        }
        let start = std::time::Instant::now();
        let doc = convert(&html);
        let elapsed = start.elapsed();
        assert!(elapsed < std::time::Duration::from_secs(1), "{elapsed:?}");
        assert!(doc.markdown.contains("deep text"), "{}", doc.markdown.len());
    }

    #[test]
    fn t4_oversized_input_errors() {
        let limits = HtmlLimits {
            max_input: 16,
            ..HtmlLimits::default()
        };
        let err = html_to_markdown(&[b'a'; 32], None, None, &limits).unwrap_err();
        assert!(err.to_string().contains("exceeds limit"), "{err}");
    }

    #[test]
    fn t8_entity_declarations_rejected_and_bad_codepoints_dropped() {
        let err = html_to_markdown(
            br#"<!ENTITY lol "lol"><!ENTITY lol2 "&lol;&lol;">"#,
            None,
            None,
            &limits(),
        )
        .unwrap_err();
        assert!(
            err.to_string()
                .contains("XML entity declarations are not allowed"),
            "{err}"
        );
        let lowered =
            html_to_markdown(b"<!entity lol \"lol\">", None, None, &limits()).unwrap_err();
        assert!(lowered.to_string().contains("not allowed"), "{lowered}");

        let doc = html_to_markdown(b"<p>a&#xD800;b&#0;c&#65;</p>", None, None, &limits()).unwrap();
        assert!(doc.markdown.contains("abcA"), "{}", doc.markdown);
    }

    #[test]
    fn t8_named_and_numeric_entities_decode() {
        let doc = convert("<p>a &amp; b &lt;c&gt; &mdash; d &#8212; f &copy;</p>");
        let md = &doc.markdown;
        assert!(md.contains('&'), "{md}");
        assert!(md.contains("\\<c\\>"), "{md}");
        assert!(md.contains(" - "), "{md}");
        assert!(md.contains('\u{a9}'), "{md}");
    }

    #[test]
    fn t13_title_is_sanitized() {
        let title =
            extract_title("<html><head><title>\x1b[31mEvil\u{202e}Title</title>".as_bytes());
        assert_eq!(title.as_deref(), Some("EvilTitle"));
        assert_eq!(extract_title(b"<html><body>none</body></html>"), None);
        let spaced = extract_title(b"<title>  Many   spaces  </title>");
        assert_eq!(spaced.as_deref(), Some("Many spaces"));
        let entities = extract_title(b"<title>A &amp; B</title>");
        assert_eq!(entities.as_deref(), Some("A & B"));
        let commented =
            extract_title(b"<head><!-- <title>Fake</title> --><title>Real</title></head>");
        assert_eq!(commented.as_deref(), Some("Real"));
    }

    #[test]
    fn math_display_attribute_emits_block_math() {
        let doc = convert(r#"<p><math alttext="x+y" display="block">fallback</math></p>"#);
        assert!(doc.markdown.contains("$$x+y$$"), "{}", doc.markdown);
    }

    #[test]
    fn article_preferred_and_chrome_dropped() {
        let doc = convert(
            r#"<html><body><nav><a href="/x">menu</a></nav><div>outside junk</div><article><p>Article body text here.</p></article><footer>foot note</footer></body></html>"#,
        );
        let md = &doc.markdown;
        assert!(md.contains("Article body text here."), "{md}");
        assert!(!md.contains("menu"), "{md}");
        assert!(!md.contains("foot note"), "{md}");
        assert!(!md.contains("outside junk"), "{md}");
    }

    #[test]
    fn fenced_code_uses_longer_fence() {
        let doc = convert("<pre><code class=\"language-rust\">let s = \"```\";\n</code></pre>");
        let md = &doc.markdown;
        assert!(md.contains("````rust"), "{md}");
        assert!(md.trim_end().ends_with("````"), "{md}");
    }

    #[test]
    fn js_only_shell_is_not_readable() {
        let doc = convert(
            "<html><head><title>App</title><style>body{color:red}</style></head><body><div id=\"root\"></div><script>window.x=1</script><noscript>Enable JS</noscript></body></html>",
        );
        assert!(!is_readable(&doc));
        assert!(doc.markdown.trim().is_empty(), "{}", doc.markdown);
        assert_eq!(doc.title.as_deref(), Some("App"));
    }

    #[test]
    fn links_unwrap_unsafe_schemes_and_resolve_relative() {
        let js = convert(r#"<p><a href="javascript:alert(1)">click</a></p>"#).markdown;
        assert!(js.contains("click"), "{js}");
        assert!(!js.contains("javascript"), "{js}");
        assert!(!js.contains("]("), "{js}");

        let data = convert(r#"<p><a href="data:text/html,x">d</a></p>"#).markdown;
        assert!(!data.contains("]("), "{data}");

        let relative = convert(r#"<p><a href="../x">doc</a></p>"#).markdown;
        assert!(
            relative.contains("[doc](https://example.com/a/x)"),
            "{relative}"
        );

        let root_relative = convert(r#"<p><a href="/top">doc</a></p>"#).markdown;
        assert!(
            root_relative.contains("[doc](https://example.com/top)"),
            "{root_relative}"
        );

        let absolute = convert(r#"<p><a href="https://ok.example/p?q=(1)">ok</a></p>"#).markdown;
        assert!(
            absolute.contains("[ok](https://ok.example/p?q=%281%29)"),
            "{absolute}"
        );
    }

    #[test]
    fn sanitize_markdown_strips_comments_images_and_directives() {
        let md = sanitize_markdown_for_typst(
            "intro <!--raw-typst #panic()--> ![x](http://a/b.png) end #set text()",
            &limits(),
        );
        assert!(!md.contains("<!--"), "{md}");
        assert!(!md.contains("-->"), "{md}");
        assert!(!md.contains("panic"), "{md}");
        assert!(!md.contains("!["), "{md}");
        assert!(md.contains("[image: x]"), "{md}");
        assert!(md.contains("\\#set"), "{md}");
        assert!(md.contains("intro") && md.contains("end"), "{md}");

        let unclosed = sanitize_markdown_for_typst("before <!-- oops", &limits());
        assert!(!unclosed.contains("<!--"), "{unclosed}");
    }

    #[test]
    fn sanitize_markdown_preserves_fences_and_safe_math() {
        let fenced = "```rust\n#![allow(dead_code)]\n<!-- keep -->\n```";
        assert_eq!(sanitize_markdown_for_typst(fenced, &limits()), fenced);

        let math = sanitize_markdown_for_typst("value $x^2$ and $$y+1$$", &limits());
        assert!(math.contains("$x^2$"), "{math}");
        assert!(math.contains("$$y+1$$"), "{math}");

        let unsafe_math = sanitize_markdown_for_typst("$\\input{/etc/passwd}$", &limits());
        assert!(!unsafe_math.contains("$\\input"), "{unsafe_math}");

        let prose = sanitize_markdown_for_typst("costs $5 and $10 today", &limits());
        assert!(prose.contains("\\$5"), "{prose}");
    }

    #[test]
    fn sanitize_markdown_strips_raw_tags_and_caps_output() {
        let md =
            sanitize_markdown_for_typst("<script>alert(1)</script>keep <b>bold</b>", &limits());
        assert!(!md.contains("<b>"), "{md}");
        assert!(md.contains("keep"), "{md}");
        assert!(md.contains("bold"), "{md}");

        let tight = HtmlLimits {
            max_output: 8,
            ..HtmlLimits::default()
        };
        let capped = sanitize_markdown_for_typst("abcdefghijklmnop", &tight);
        assert!(capped.len() <= 8, "{capped}");
    }

    #[test]
    fn windows_1252_and_bom_decoding() {
        let bytes = b"caf\xe9 \x93quoted\x94 \x80";
        let decoded = decode_html_bytes(bytes, Some("text/html; charset=ISO-8859-1"));
        assert!(decoded.contains("caf\u{e9}"), "{decoded}");
        assert!(decoded.contains('\u{201c}'), "{decoded}");
        assert!(decoded.contains('\u{20ac}'), "{decoded}");

        let utf8 = decode_html_bytes("\u{feff}hello".as_bytes(), Some("text/html; charset=utf-8"));
        assert_eq!(utf8, "hello");
    }

    #[test]
    fn structure_maps_to_markdown() {
        let doc = convert(
            "<article><h1>Title</h1><p>One <strong>bold</strong> and <em>soft</em>.</p><ul><li>a</li><li>b</li></ul><ol><li>c</li></ol><blockquote><p>quote</p></blockquote><hr><pre>code\n</pre><table><tr><th>h1</th><th>h2</th></tr><tr><td>c1</td><td>c2</td></tr></table></article>",
        );
        let md = &doc.markdown;
        assert!(md.contains("# Title"), "{md}");
        assert!(md.contains("One **bold** and *soft*."), "{md}");
        assert!(md.contains("**bold**"), "{md}");
        assert!(md.contains("*soft*"), "{md}");
        assert!(md.contains("- a"), "{md}");
        assert!(md.contains("1. c"), "{md}");
        assert!(md.contains("> quote"), "{md}");
        assert!(md.contains("---"), "{md}");
        assert!(md.contains("| h1 | h2 |"), "{md}");
        assert!(md.contains("| --- | --- |"), "{md}");
        assert!(md.contains("| c1 | c2 |"), "{md}");
    }

    #[test]
    fn hidden_and_role_chrome_dropped() {
        let doc = convert(
            r#"<body><div hidden>secret</div><div aria-hidden="true">secret2</div><div role="complementary">secret3</div><p>visible</p></body>"#,
        );
        let md = &doc.markdown;
        assert!(md.contains("visible"), "{md}");
        assert!(!md.contains("secret"), "{md}");
    }

    #[test]
    fn readability_counts_plain_words() {
        let body = "lorem ipsum dolor sit amet ".repeat(20);
        let doc = convert(&format!("<article><p>{body}</p></article>"));
        assert!(is_readable(&doc), "{} {}", doc.text_chars, doc.words);
        assert!(doc.words >= 100, "{}", doc.words);
        assert!(doc.text_chars >= 200, "{}", doc.text_chars);
    }

    #[test]
    fn stray_markup_stays_text() {
        let unclosed = convert("<p>before <!-- never closed");
        assert_eq!(unclosed.markdown.trim(), "before");
        let entity = convert("<p>5 &lt; 3</p>");
        assert!(entity.markdown.contains("5 \\< 3"), "{}", entity.markdown);
        let arrow = convert("<p>a --&gt; b</p>");
        assert!(!arrow.markdown.contains("-->"), "{}", arrow.markdown);
        assert!(arrow.markdown.contains("a --\\> b"), "{}", arrow.markdown);
    }

    #[test]
    fn mathjax_delimiters_become_markdown_math() {
        let inline = convert(r"<p>Hidden state \(h_t\) and cell \(c_t\) grow.</p>").markdown;
        assert!(inline.contains("$h_t$"), "{inline}");
        assert!(inline.contains("$c_t$"), "{inline}");
        assert!(!inline.contains("\\("), "{inline}");

        let display = convert(r"<p>So \[a + b = c\] holds.</p>").markdown;
        assert!(display.contains("$$a + b = c$$"), "{display}");

        let spaced = convert(r"<p>before \(x\) after</p>").markdown;
        assert!(spaced.contains("before $x$ after"), "{spaced}");

        let denser = convert(r"<p>a \(x\) b \(y\) c</p>").markdown;
        assert!(denser.contains("a $x$ b $y$ c"), "{denser}");
    }

    #[test]
    fn unsafe_mathjax_stays_literal_text() {
        for html in [
            r"<p>bad \(\def\x{1}\) end</p>",
            r"<p>bad \(\input{/etc/passwd}\) end</p>",
            r"<p>bad \(\newcommand{\x}{y}\) end</p>",
            r"<p>bad \(a#b\) end</p>",
            r"<p>empty \(\) end</p>",
            r"<p>dangling \( math</p>",
        ] {
            let md = convert(html).markdown;
            assert!(!md.contains('$'), "{html} -> {md}");
        }
    }

    #[test]
    fn image_alt_is_escaped_everywhere() {
        let md = convert(r#"<p><img src="a.png" alt="$x$ #set \left"></p>"#).markdown;
        assert!(md.contains("[image: "), "{md}");
        assert_eq!(unescaped_count(&md, "$"), 0, "{md}");
        assert_eq!(unescaped_count(&md, "#"), 0, "{md}");
        assert!(!md.contains("!["), "{md}");

        let sanitized = sanitize_markdown_for_typst(r"![$x$ \left](a.png)", &limits());
        assert!(sanitized.contains("[image: "), "{sanitized}");
        assert_eq!(unescaped_count(&sanitized, "$"), 0, "{sanitized}");
    }

    #[test]
    fn sanitize_markdown_fences_follow_commonmark() {
        assert_eq!(
            sanitize_markdown_for_typst("a ``` b #c", &limits()),
            "a ``` b \\#c"
        );

        let unclosed = sanitize_markdown_for_typst("```rust\ncode #x\n", &limits());
        assert!(unclosed.starts_with("```rust\n"), "{unclosed}");
        assert!(unclosed.contains("code #x"), "{unclosed}");
        assert!(unclosed.ends_with("\n```"), "{unclosed}");

        let tilde = sanitize_markdown_for_typst("~~~\n#set text()\n~~~\n#set", &limits());
        assert!(tilde.contains("~~~\n#set text()\n~~~"), "{tilde}");
        assert!(tilde.contains("\\#set"), "{tilde}");

        let indented = sanitize_markdown_for_typst("    ```\n#set\n    ```", &limits());
        assert!(!indented.contains("```\n#set"), "{indented}");
        assert!(indented.contains("\\#set"), "{indented}");

        let trailing = sanitize_markdown_for_typst("```\na\n``` x\nb\n```", &limits());
        assert!(trailing.contains("``` x"), "{trailing}");
        assert!(trailing.ends_with("b\n```"), "{trailing}");
    }

    #[test]
    fn sanitize_markdown_strips_reference_and_multiline_images() {
        let md =
            sanitize_markdown_for_typst("a ![one][ref] b ![two][] c ![three](x.png) d", &limits());
        assert_eq!(md, "a [image: one] b [image: two] c [image: three] d");

        let multiline =
            sanitize_markdown_for_typst("![first line\nsecond line](x.png) tail", &limits());
        assert!(
            multiline.starts_with("[image: first line second line]"),
            "{multiline}"
        );
        assert!(multiline.ends_with(" tail"), "{multiline}");
        assert!(!multiline.contains("!["), "{multiline}");
    }

    #[test]
    fn title_and_image_scans_are_linear() {
        let mut comments = String::with_capacity(20_000 * 11);
        for _ in 0..20_000 {
            comments.push_str("<!-- <title> ");
        }
        let started = std::time::Instant::now();
        assert_eq!(extract_title(comments.as_bytes()), None);
        let elapsed = started.elapsed();
        assert!(
            elapsed < std::time::Duration::from_millis(200),
            "{elapsed:?}"
        );

        let mut images = String::with_capacity(100_000);
        for _ in 0..50_000 {
            images.push_str("![");
        }
        let started = std::time::Instant::now();
        let md = sanitize_markdown_for_typst(&images, &limits());
        let elapsed = started.elapsed();
        assert!(
            elapsed < std::time::Duration::from_millis(200),
            "{elapsed:?}"
        );
        assert_eq!(md.len(), images.len());
    }

    #[test]
    fn mathjax_survives_the_full_conversion_chain() {
        let doc = convert(
            r#"<article><h1>LSTM</h1><p>Gates \(f_t = \sigma(W_f h_{t-1} + b_f)\) open.</p><p>\[ c_t = f_t \odot c_{t-1} + i_t \odot \tilde{c}_t \]</p></article>"#,
        );
        let md = sanitize_markdown_for_typst(&doc.markdown, &limits());
        assert!(md.contains("$f_t = \\sigma(W_f h_{t-1} + b_f)$"), "{md}");
        assert!(md.contains("$$c_t = f_t \\odot c_{t-1}"), "{md}");
        assert!(!md.contains("\\("), "{md}");
        assert!(!md.contains("\\["), "{md}");
    }

    #[test]
    fn multi_block_link_never_leaks_broken_markdown() {
        let doc = convert(
            r#"<article><a href="http://distill.pub/2016/augmented-rnns/"><div><h4>Attention and Augmented RNNs</h4><em>On Distill</em><img src="x.png"/></div></a></article>"#,
        );
        let md = &doc.markdown;
        assert!(!md.contains(")["), "{md}");
        assert!(!md.contains("\n]("), "{md}");
        assert!(md.contains("[image]"), "{md}");
        let line = md
            .lines()
            .find(|line| line.contains("distill.pub"))
            .expect("link line");
        assert_eq!(
            line, "[Attention and Augmented RNNs](http://distill.pub/2016/augmented-rnns/)",
            "{md}"
        );
        assert_eq!(md.matches("](http://").count(), 1, "{md}");
    }

    #[test]
    fn inline_and_card_links_stay_single_line() {
        let inline =
            convert(r#"<p>see <a href="https://ok.example/a">two<br>words</a> here</p>"#).markdown;
        assert!(
            inline
                .lines()
                .any(|line| line == "[two words](https://ok.example/a)"),
            "{inline}"
        );

        let empty = convert(r#"<p><a href="https://ok.example/b">   </a>after</p>"#).markdown;
        assert!(!empty.contains("](https://ok.example/b)"), "{empty}");
        assert!(empty.contains("after"), "{empty}");

        let card = convert(
            r#"<article><a href="/card"><div><h3>Card Title</h3><p>Long body copy that must not become a label.</p></div></a></article>"#,
        )
        .markdown;
        assert!(
            card.contains("[Card Title](https://example.com/card)"),
            "{card}"
        );
        assert!(!card.contains("Long body copy"), "{card}");
    }

    #[test]
    fn image_tokens_resolve_to_local_files_or_placeholders() {
        let html = r#"<article><p>Intro text with enough words to look like real prose for a reader.</p><img src="fig one.png" alt="diagram"><img src="https://cdn.example/b.png" alt="$secret$"><img src="data:image/svg+xml;base64,AAA" alt="inline"></article>"#;
        let (doc, images) = html_to_markdown_with_images(
            html.as_bytes(),
            Some("text/html"),
            Some("https://example.com/post/"),
            &limits(),
        )
        .expect("conversion");
        assert_eq!(images.len(), 2, "{images:?}");
        assert_eq!(images[0].token, "HOJAIMGTOKEN0001");
        assert_eq!(images[0].src, "https://example.com/post/fig%20one.png");
        assert_eq!(images[1].token, "HOJAIMGTOKEN0002");
        assert_eq!(images[1].src, "https://cdn.example/b.png");
        assert!(
            doc.markdown.contains("\n\nHOJAIMGTOKEN0001\n\n"),
            "{}",
            doc.markdown
        );
        assert!(!doc.markdown.contains("!["), "{}", doc.markdown);

        let resolved = HashMap::from([(0usize, "img/i0001.png".to_string())]);
        let md = resolve_image_tokens(&doc.markdown, &images, &resolved);
        assert!(md.contains("\n\n![diagram](img/i0001.png)\n\n"), "{md}");
        assert!(md.contains("[image: \\$secret\\$]"), "{md}");
        assert!(!md.contains("HOJAIMGTOKEN"), "{md}");
        assert!(!md.contains("data:"), "{md}");
    }

    #[test]
    fn lazy_images_prefer_data_src_and_tokens_are_capped() {
        let lazy = r#"<article><img src="data:image/gif;base64,R0lGOD" data-src="https://cdn.example/lazy.png" alt="lazy"></article>"#;
        let (_, images) = html_to_markdown_with_images(
            lazy.as_bytes(),
            None,
            Some("https://example.com/"),
            &limits(),
        )
        .expect("lazy image");
        assert_eq!(images.len(), 1, "{images:?}");
        assert_eq!(images[0].src, "https://cdn.example/lazy.png");

        let mut many = String::from("<article>");
        for index in 0..(MAX_IMAGES + 8) {
            many.push_str(&format!(
                r#"<img src="https://cdn.example/{index}.png" alt="{index}">"#
            ));
        }
        many.push_str("</article>");
        let (_, capped) = html_to_markdown_with_images(
            many.as_bytes(),
            None,
            Some("https://example.com/"),
            &limits(),
        )
        .expect("many images");
        assert_eq!(capped.len(), MAX_IMAGES);
        assert_eq!(
            capped[MAX_IMAGES - 1].token,
            format!("HOJAIMGTOKEN{MAX_IMAGES:04}")
        );
    }

    #[test]
    fn deep_lists_and_wide_tables_are_bounded() {
        let mut html = String::new();
        for _ in 0..5_000 {
            html.push_str("<ul><li>");
        }
        html.push_str("deep item");
        for _ in 0..5_000 {
            html.push_str("</li></ul>");
        }
        let start = std::time::Instant::now();
        let lists = convert(&html);
        assert!(start.elapsed() < std::time::Duration::from_secs(1));
        assert!(lists.markdown.contains("deep item"));

        let mut table = String::from("<table><tr>");
        for _ in 0..80 {
            table.push_str("<td>c</td>");
        }
        table.push_str("</tr></table>");
        let wide = convert(&table);
        assert!(
            wide.markdown.matches(" --- |").count() <= 50,
            "{}",
            wide.markdown
        );
    }

    #[test]
    fn links_keep_spaces_and_captions_are_not_quotes() {
        let html = r#"<article>
            <p>Releasing <a href="https://github.com/karpathy/char-rnn">code on Github</a> that allows training.</p>
            <div class="imgcap"><div class="thecap">Each rectangle is a vector.</div></div>
            <p>Body text follows.</p>
        </article>"#;
        let doc = html_to_markdown(
            html.as_bytes(),
            None,
            Some("https://karpathy.github.io/"),
            &limits(),
        )
        .expect("convert");
        assert!(
            doc.markdown
                .contains("[code on Github](https://github.com/karpathy/char-rnn) that allows"),
            "space after </a> must stay: {}",
            doc.markdown
        );
        assert!(
            doc.markdown
                .contains("<figcaption>\n\nEach rectangle is a vector.\n\n</figcaption>"),
            "caption should render as a centered figure caption: {}",
            doc.markdown
        );
        assert!(
            !doc.markdown.contains("> Each rectangle"),
            "captions must not become blockquotes: {}",
            doc.markdown
        );
        assert!(
            doc.markdown.contains("\n\nBody text follows."),
            "body after caption should stay a normal paragraph: {}",
            doc.markdown
        );
    }

    #[test]
    fn figcaption_keeps_inline_markdown_and_real_quotes_keep_their_bar() {
        let html = r#"<article><figure><figcaption>Recurrent Neural Networks have <em>loops</em>.</figcaption></figure><blockquote><p>A real quote.</p></blockquote></article>"#;
        let md = convert(html).markdown;
        assert!(
            md.contains("<figcaption>\n\nRecurrent Neural Networks have *loops*.\n\n</figcaption>"),
            "{md}"
        );
        assert!(md.contains("> A real quote."), "{md}");
    }

    #[test]
    fn link_labels_escape_brackets_once() {
        let md = convert(
            r#"<p>See <a href="https://example.com/paper">Hochreiter (1991) [German]</a> here.</p>"#,
        )
        .markdown;
        assert!(
            md.contains("[Hochreiter (1991) \\[German\\]](https://example.com/paper)"),
            "{md}"
        );
        assert!(!md.contains("\\\\["), "brackets escaped twice: {md}");
    }

    #[test]
    fn wrapped_figures_keep_the_html_width_hint() {
        let html = r#"<article><div style="width:11.8%; margin-left:auto; margin-right:auto;"><img src="img/rnn.png" alt></div><img src="img/wide.png" width="180"><figure style="width: 70%"><img src="img/diagram.png" alt="d"></figure></article>"#;
        let (_, images) = html_to_markdown_with_images(
            html.as_bytes(),
            None,
            Some("https://example.com/"),
            &limits(),
        )
        .expect("convert");
        assert_eq!(images.len(), 3, "{images:?}");
        assert_eq!(
            images[0].width_hint,
            Some(ImageWidthHint::Percent(11.8)),
            "{images:?}"
        );
        assert_eq!(images[1].width_hint, Some(ImageWidthHint::Px(180.0)));
        assert_eq!(images[2].width_hint, Some(ImageWidthHint::Percent(70.0)));

        assert_eq!(
            extract_css_width_hint(None, Some("color: red; width: 12px")),
            Some(ImageWidthHint::Px(12.0))
        );
        assert_eq!(
            extract_css_width_hint(Some("100%"), None),
            Some(ImageWidthHint::Percent(100.0))
        );
        assert_eq!(
            extract_css_width_hint(Some("240"), None),
            Some(ImageWidthHint::Px(240.0))
        );
        assert_eq!(extract_css_width_hint(Some("auto"), None), None);
        assert_eq!(extract_css_width_hint(None, None), None);
    }

    #[test]
    fn published_dates_come_from_chrome_not_body_text() {
        let karpathy = br#"<html><body><div class="post"><header><h1>Unreasonable</h1><p class="meta">May 21, 2015</p></header><p>Body.</p></div></body></html>"#;
        assert_eq!(
            extract_published_date(karpathy).as_deref(),
            Some("May 21, 2015")
        );

        let time_tag =
            br#"<article><h1>T</h1><time datetime="2015-05-21">May 21, 2015</time></article>"#;
        assert_eq!(
            extract_published_date(time_tag).as_deref(),
            Some("May 21, 2015")
        );

        let time_attr = br#"<article><time datetime="2015-05-21T08:00:00Z"></time></article>"#;
        assert_eq!(
            extract_published_date(time_attr).as_deref(),
            Some("2015-05-21")
        );

        let meta = br#"<html><head><meta property="article:published_time" content="2016-08-27T00:00:00+00:00"></head><body><p>x</p></body></html>"#;
        assert_eq!(extract_published_date(meta).as_deref(), Some("2016-08-27"));

        let meta_name = br#"<html><head><meta name="date" content="2019-01-02"></head></html>"#;
        assert_eq!(
            extract_published_date(meta_name).as_deref(),
            Some("2019-01-02")
        );

        let ambiguous = br#"<p class="meta">Posted by <a href="/a">Andrej</a></p>"#;
        assert_eq!(extract_published_date(ambiguous), None);

        let empty = br#"<article><p>no chrome here</p></article>"#;
        assert_eq!(extract_published_date(empty), None);
        assert_eq!(extract_published_date(b""), None);
    }

    #[test]
    fn detects_ancestor_code_lang_and_drops_footer_and_more_posts() {
        let html = r#"<html><body>
            <p>Intro text.</p>
            <div class="language-python highlighter-rouge">
              <div class="highlight"><pre class="highlight"><code>class RNN:
  def step(self, x):
    return x</code></pre></div>
            </div>
            <section>
              <hr>
              <h4>More Posts</h4>
              <a href="https://example.com/p1"><div><h3>Post 1</h3></div></a>
              <a href="https://example.com/p2"><div><h3>Post 2</h3></div></a>
            </section>
            <div id="footer">Built with Hakyll</div>
        </body></html>"#;
        let doc = html_to_markdown(
            html.as_bytes(),
            None,
            Some("https://example.com/"),
            &limits(),
        )
        .expect("convert");
        assert!(
            doc.markdown.contains("```python\nclass RNN:"),
            "{}",
            doc.markdown
        );
        assert!(!doc.markdown.contains("More Posts"), "{}", doc.markdown);
        assert!(!doc.markdown.contains("Hakyll"), "{}", doc.markdown);
    }
}
