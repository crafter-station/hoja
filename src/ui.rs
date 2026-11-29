use std::io::Write;

use anyhow::Result;
use crossterm::cursor::MoveTo;
use crossterm::execute;
use crossterm::style::{Color, ResetColor, SetBackgroundColor, SetForegroundColor};
use crossterm::terminal::{Clear, ClearType};

use crate::kitty::TerminalMetrics;
use crate::layout::FitMode;
use crate::modes::{HighlightColor, ToolMode, ViewMode};
use crate::recolor::InkMode;
use crate::term_text::{display_width, fit_cols, sanitize, sanitize_multiline};
use crate::theme::{Rgb, Theme};

const MIN_FULL_COLS: i32 = 24;
const MIN_INSET_COLS: i32 = 20;
const MIN_TITLE_CHARS: i32 = 6;
const CLUSTER_SEP: &str = " · ";
const ANNOT_CARD_MAX_COLS: usize = 72;
const NOTE_PLACEHOLDER: &str = "(no note yet - press e to add)";
const LONG_HINT: &str = "Tab mode · ? help";
const LONG_HINT_DOCS: &str = "b docs · ? help";
const LONG_HINT_RAIL: &str = "B rail · ? help";
const SHORT_HINT: &str = "? help";
const SPREAD_FLAG: &str = "2up";
const FETCH_FLAG: &str = "fetching";

#[derive(Debug, Clone, Copy)]
pub struct StatusModel<'a> {
    pub title: &'a str,
    pub page_1: i32,
    pub total: i32,
    pub zoom_pct: u32,
    pub fit: FitMode,
    pub crop_on: bool,
    pub ink: InkMode,
    pub view: ViewMode,
    pub tool: ToolMode,
    pub color: HighlightColor,
    pub search: Option<(&'a str, usize, usize)>,
    pub message: Option<&'a str>,
    pub prompt: Option<(&'a str, &'a str)>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, Default)]
pub struct StatusExtras {
    pub doc_pos: Option<(usize, usize, bool)>,
    pub agent_hidden: bool,
    pub rail_pinned: bool,
    pub perf: Option<(u16, u16, &'static str)>,
    pub spread: bool,
    pub fetching: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Muted,
    Strong,
    Pill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusPalette {
    pub bar_bg: Rgb,
    pub muted: Rgb,
    pub strong: Rgb,
    pub pill_bg: Rgb,
    pub pill_fg: Rgb,
}

pub fn status_palette(theme: Theme, tool: ToolMode, color: HighlightColor) -> StatusPalette {
    let bar_bg = theme.bg.mix(theme.fg, 0.10);
    let pill_bg = match tool {
        ToolMode::Read => bar_bg.mix(theme.fg, 0.14),
        ToolMode::Snip => bar_bg.mix(theme.fg, 0.20),
        ToolMode::Highlight | ToolMode::Note => bar_bg.mix(color.rgb(), 0.35),
    };
    StatusPalette {
        bar_bg,
        muted: theme.bg.mix(theme.fg, 0.65),
        strong: theme.bg.mix(theme.fg, 0.92),
        pill_bg,
        pill_fg: theme.fg,
    }
}

#[derive(Debug, Clone, Copy)]
struct Attempt {
    title: bool,
    flags: bool,
    hint: u8,
    zoom: bool,
    search: bool,
}

#[allow(dead_code)]
pub fn layout_status(m: &StatusModel<'_>, cols: u16) -> Vec<(u16, String, Tone)> {
    layout_status_ex(m, StatusExtras::default(), cols)
}

#[allow(dead_code)]
pub fn layout_status_ex(
    m: &StatusModel<'_>,
    ex: StatusExtras,
    cols: u16,
) -> Vec<(u16, String, Tone)> {
    if cols == 0 {
        return Vec::new();
    }
    let cols_i = cols as i32;
    let counter = doc_counter(ex);

    if let Some((label, text)) = m.prompt {
        return prompt_layout(label, text, cols);
    }
    if let Some(msg) = m.message {
        return message_layout(m, msg, cols);
    }

    let page_text = format!("{}/{}", m.page_1, m.total);
    if cols_i < MIN_FULL_COLS {
        let text = sanitize(&page_text, cols as usize);
        let len = text.chars().count() as i32;
        let start = ((cols_i - len) / 2).max(0);
        if text.is_empty() {
            return Vec::new();
        }
        return vec![(start as u16, text, Tone::Strong)];
    }

    let has_title = !sanitize(m.title, 1).is_empty();
    let has_search = m.search.is_some();
    let long_hint = long_hint(ex, cols);

    let ladder = [
        Attempt {
            title: has_title,
            flags: true,
            hint: 2,
            zoom: true,
            search: has_search,
        },
        Attempt {
            title: has_title,
            flags: true,
            hint: 1,
            zoom: true,
            search: has_search,
        },
        Attempt {
            title: false,
            flags: true,
            hint: 2,
            zoom: true,
            search: has_search,
        },
        Attempt {
            title: false,
            flags: true,
            hint: 1,
            zoom: true,
            search: has_search,
        },
        Attempt {
            title: false,
            flags: false,
            hint: 2,
            zoom: true,
            search: has_search,
        },
        Attempt {
            title: false,
            flags: false,
            hint: 1,
            zoom: true,
            search: has_search,
        },
        Attempt {
            title: false,
            flags: false,
            hint: 0,
            zoom: true,
            search: has_search,
        },
        Attempt {
            title: false,
            flags: false,
            hint: 0,
            zoom: false,
            search: has_search,
        },
        Attempt {
            title: false,
            flags: false,
            hint: 0,
            zoom: false,
            search: false,
        },
    ];

    for attempt in ladder {
        if let Some(segs) = compose(m, cols_i, attempt, counter.as_deref(), ex, long_hint) {
            return segs;
        }
    }

    let (center, len) = build_center(m, false, false);
    let start = ((cols_i - len) / 2).max(0);
    let mut out = Vec::new();
    for (off, text, tone) in center {
        let col = start + off;
        if col >= cols_i {
            break;
        }
        let text = fit_cols(&text, (cols_i - col) as usize);
        if text.is_empty() {
            continue;
        }
        out.push((col as u16, text, tone));
    }
    out
}

fn doc_counter(ex: StatusExtras) -> Option<String> {
    match ex.doc_pos {
        Some((idx, total, unread)) if idx > 0 && total > 1 => {
            Some(format!("{idx}/{total}{}", if unread { "*" } else { "" }))
        }
        _ => None,
    }
}

fn long_hint(ex: StatusExtras, cols: u16) -> &'static str {
    match ex.doc_pos {
        Some((_, total, _)) if total > 1 => {
            if cols >= RAIL_SHOW_COLS || (ex.rail_pinned && cols >= RAIL_HIDE_COLS) {
                LONG_HINT_RAIL
            } else {
                LONG_HINT_DOCS
            }
        }
        _ => LONG_HINT,
    }
}

fn compose(
    m: &StatusModel<'_>,
    cols: i32,
    attempt: Attempt,
    counter: Option<&str>,
    ex: StatusExtras,
    long_hint: &str,
) -> Option<Vec<(u16, String, Tone)>> {
    let pill = format!(" {} ", m.tool.pill());
    let pill_len = pill.chars().count() as i32;

    let (center, center_len) = build_center(m, attempt.zoom, attempt.search);
    if center_len > cols {
        return None;
    }
    let start = (cols - center_len) / 2;
    let end = start + center_len - 1;

    if pill_len + 2 > start {
        return None;
    }

    let mut out: Vec<(u16, String, Tone)> = Vec::new();
    out.push((0, pill, Tone::Pill));

    if attempt.title {
        let title_col = pill_len + 2;
        let avail = start - title_col - 2;
        if avail < MIN_TITLE_CHARS {
            return None;
        }
        let label = match counter {
            Some(counter) => format!("{counter} {}", m.title),
            None => m.title.to_string(),
        };
        let title = fit_cols(&sanitize(&label, avail as usize), avail as usize);
        if title.is_empty() {
            return None;
        }
        out.push((title_col as u16, title, Tone::Muted));
    } else if let Some(counter) = counter {
        let counter_col = pill_len + 2;
        let avail = start - counter_col - 2;
        if avail >= counter.chars().count() as i32 {
            out.push((counter_col as u16, counter.to_string(), Tone::Muted));
        }
    }

    let right_text = build_right(m, attempt.flags, attempt.hint, ex, long_hint);
    if let Some(right) = right_text {
        let right_len = right.chars().count() as i32;
        let avail = (cols - 1) - (end + 3);
        if right_len > avail {
            return None;
        }
        out.push(((cols - 1 - right_len) as u16, right, Tone::Muted));
    }

    for (off, text, tone) in center {
        out.push(((start + off) as u16, text, tone));
    }
    out.sort_by_key(|(col, _, _)| *col);
    Some(out)
}

fn build_center(m: &StatusModel<'_>, zoom: bool, search: bool) -> (Vec<(i32, String, Tone)>, i32) {
    let mut segs: Vec<(i32, String, Tone)> = Vec::new();
    let mut cursor = 0i32;

    let page = format!("{}/{}", m.page_1, m.total);
    segs.push((cursor, page.clone(), Tone::Strong));
    cursor += display_width(&page) as i32;

    if zoom {
        let text = format!("{}%", m.zoom_pct);
        segs.push((cursor, CLUSTER_SEP.to_string(), Tone::Muted));
        cursor += display_width(CLUSTER_SEP) as i32;
        segs.push((cursor, text.clone(), Tone::Muted));
        cursor += display_width(&text) as i32;
    }
    if search && let Some(text) = search_text(m) {
        segs.push((cursor, CLUSTER_SEP.to_string(), Tone::Muted));
        cursor += display_width(CLUSTER_SEP) as i32;
        segs.push((cursor, text.clone(), Tone::Strong));
        cursor += display_width(&text) as i32;
    }

    (segs, cursor)
}

fn build_right(
    m: &StatusModel<'_>,
    flags: bool,
    hint: u8,
    ex: StatusExtras,
    long_hint: &str,
) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if flags && let Some(text) = flag_text_ex(m, ex) {
        parts.push(text);
    }
    if hint >= 2 {
        parts.push(long_hint.to_string());
    } else if hint == 1 {
        parts.push(SHORT_HINT.to_string());
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(CLUSTER_SEP))
    }
}

fn flag_text_ex(m: &StatusModel<'_>, ex: StatusExtras) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if let Some((fps, ms, tag)) = ex.perf {
        parts.push(format!("{fps}fps · {ms}ms · {tag}"));
    }
    if let Some(base) = flag_text(m) {
        parts.push(base);
    }
    if ex.agent_hidden {
        parts.push("agent off".to_string());
    }
    if ex.spread {
        parts.push(SPREAD_FLAG.to_string());
    }
    if ex.fetching > 0 {
        parts.push(fetch_flag(ex.fetching));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(CLUSTER_SEP))
    }
}

fn fetch_flag(pending: usize) -> String {
    if pending > 1 {
        format!("{FETCH_FLAG} {pending}")
    } else {
        FETCH_FLAG.to_string()
    }
}

fn flag_text(m: &StatusModel<'_>) -> Option<String> {
    let mut flags: Vec<&str> = Vec::new();
    if m.fit == FitMode::Page {
        flags.push("fit-p");
    }
    if !m.crop_on {
        flags.push("full");
    }
    if m.ink == InkMode::Paper {
        flags.push("paper");
    }
    if m.view == ViewMode::Single {
        flags.push(m.view.label());
    }
    if flags.is_empty() {
        None
    } else {
        Some(flags.join(" · "))
    }
}

fn search_text(m: &StatusModel<'_>) -> Option<String> {
    m.search.map(|(q, cur, tot)| {
        let q = sanitize(q, 24);
        format!("/{q} [{cur}/{tot}]")
    })
}

fn prompt_layout(label: &str, text: &str, cols: u16) -> Vec<(u16, String, Tone)> {
    let cols_usize = cols as usize;
    let label = sanitize(label, cols_usize);
    let prefix = format!("[{label}] ");
    let prefix_len = prefix.chars().count();
    let body = sanitize(text, text.chars().count().max(1) + 8);

    if prefix_len + 1 < cols_usize {
        let budget = cols_usize - prefix_len - 1;
        let tail = tail_cells(&body, budget);
        let mut segs = vec![(0u16, prefix, Tone::Pill)];
        segs.push((prefix_len as u16, format!("{tail}_"), Tone::Strong));
        segs
    } else {
        let budget = cols_usize.saturating_sub(1);
        let tail = tail_cells(&body, budget);
        vec![(0u16, format!("{tail}_"), Tone::Strong)]
    }
}

fn message_layout(m: &StatusModel<'_>, msg: &str, cols: u16) -> Vec<(u16, String, Tone)> {
    let cols_i = cols as i32;
    let page = sanitize(&format!("{}/{}", m.page_1, m.total), cols as usize);
    if page.is_empty() {
        return Vec::new();
    }
    let page_len = page.chars().count() as i32;
    let inset = i32::from(cols_i >= MIN_INSET_COLS);
    let page_start = (cols_i - inset - page_len).max(0);
    let msg_col = inset.min(page_start);

    let mut out = Vec::new();
    let avail = page_start - msg_col - 2;
    if avail > 0 {
        let text = fit_cols(&sanitize(msg, avail as usize), avail as usize);
        if !text.is_empty() {
            out.push((msg_col as u16, text, Tone::Strong));
        }
    }
    out.push((page_start as u16, page, Tone::Strong));
    out
}

fn tail_cells(s: &str, max_cols: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut width = 0usize;
    let mut start = chars.len();
    for (index, ch) in chars.iter().enumerate().rev() {
        let cells = crate::term_text::char_display_width(*ch);
        if width + cells > max_cols {
            break;
        }
        width += cells;
        start = index;
    }
    chars[start..].iter().collect()
}

#[allow(dead_code)]
pub fn draw_status_bar(
    out: &mut impl Write,
    metrics: TerminalMetrics,
    m: &StatusModel<'_>,
    theme: Theme,
) -> Result<()> {
    draw_status_bar_ex(out, metrics, m, StatusExtras::default(), theme)
}

#[allow(dead_code)]
pub fn draw_status_bar_ex(
    out: &mut impl Write,
    metrics: TerminalMetrics,
    m: &StatusModel<'_>,
    ex: StatusExtras,
    theme: Theme,
) -> Result<()> {
    if metrics.cols == 0 || metrics.rows == 0 {
        return Ok(());
    }
    let cols = metrics.cols as usize;
    let row = metrics.rows.saturating_sub(1);
    let palette = status_palette(theme, m.tool, m.color);

    execute!(
        out,
        MoveTo(0, row),
        SetBackgroundColor(to_color(palette.bar_bg)),
        SetForegroundColor(to_color(palette.bar_bg))
    )?;
    out.write_all(" ".repeat(cols).as_bytes())?;

    for (col, text, tone) in layout_status_ex(m, ex, metrics.cols) {
        let (bg, fg) = match tone {
            Tone::Muted => (palette.bar_bg, palette.muted),
            Tone::Strong => (palette.bar_bg, palette.strong),
            Tone::Pill => (palette.pill_bg, palette.pill_fg),
        };
        execute!(
            out,
            MoveTo(col, row),
            SetBackgroundColor(to_color(bg)),
            SetForegroundColor(to_color(fg))
        )?;
        out.write_all(text.as_bytes())?;
    }

    execute!(out, ResetColor)?;
    Ok(())
}

pub const HELP_SECTIONS: &[(&str, &[(&str, &str)])] = &[
    (
        "Navigate",
        &[
            ("↑/↓, j/k, wheel", "smooth continuous scroll"),
            ("d / u", "half viewport down / up"),
            ("Space / Shift+Space", "next / previous page"),
            ("PageUp / PageDown", "previous / next page"),
            ("Home / End, g / G", "first / last page"),
            ("← / →", "pan when zoomed, else prev/next page"),
            ("Backspace", "jump back (within or across docs)"),
            ("[ / ], H / L", "prev / next doc in stack"),
            (";", "link hints (a-z open, A-Z background)"),
            ("b / '", "doc switcher / swap last doc"),
        ],
    ),
    (
        "View",
        &[
            ("+ / = / - / 0", "zoom in / out / reset"),
            ("f", "toggle fit-width / fit-page"),
            ("m", "toggle auto-crop / full margins"),
            ("p / i", "toggle OKLab theme / paper"),
            ("c", "toggle continuous / single page"),
            ("S", "toggle 2-page spread (>=160 cols)"),
            ("x / B", "close doc / toggle wide rail"),
            ("D", "toggle live FPS / perf HUD"),
        ],
    ),
    (
        "Find & Outline",
        &[
            ("/", "full-text search"),
            ("F", "search across all open docs"),
            ("n / N", "next / previous search match"),
            ("o", "outline modal"),
            ("Esc", "clear search, then back to READ (q quits)"),
        ],
    ),
    (
        "Tools & Annotations",
        &[
            ("Tab", "cycle READ / SNIP / HL / NOTE"),
            ("s / h / a", "snip / highlight / note mode (Esc -> READ)"),
            ("READ drag", "select text line by line, copies on release"),
            ("1 2 3 4", "color: amber / mint / sky / rose"),
            ("drag", "Snip 2x PNG / HL text / Note"),
            ("click (NOTE)", "drop a point note"),
            ("click", "inspect/delete HL or note, or link"),
            ("y / @", "handoff visible viewport"),
            ("t / A", "annotations drawer & Markdown export"),
            ("v / T", "toggle agent layer / stack annotations"),
            ("? / q", "toggle help / quit"),
        ],
    ),
    (
        "Annotations Drawer",
        &[
            ("t / A", "open drawer"),
            ("Enter", "jump to annotation"),
            ("e", "edit note"),
            ("dd", "delete (u undoes)"),
            ("u", "undo delete"),
            ("k", "keep agent mark into your notes"),
            ("a", "filter by author"),
            ("y", "export Markdown"),
            ("/", "filter"),
        ],
    ),
];

#[derive(Debug, Clone, Copy)]
enum HelpLine<'a> {
    Gap,
    Section(&'a str),
    Entry(&'a str, &'a str),
}

type HelpSection = (&'static str, &'static [(&'static str, &'static str)]);

fn build_help_lines(sections: &'static [HelpSection]) -> Vec<HelpLine<'static>> {
    let mut lines = Vec::new();
    for (idx, (section, entries)) in sections.iter().enumerate() {
        if idx > 0 {
            lines.push(HelpLine::Gap);
        }
        lines.push(HelpLine::Section(section));
        for &(key, desc) in *entries {
            lines.push(HelpLine::Entry(key, desc));
        }
    }
    lines
}

fn help_columns(cols: usize) -> (Vec<HelpLine<'static>>, Vec<HelpLine<'static>>) {
    if cols >= 90 && HELP_SECTIONS.len() > 1 {
        let total: usize = HELP_SECTIONS.iter().map(|(_, e)| e.len() + 2).sum();
        let mut acc = 0usize;
        let mut split = HELP_SECTIONS.len();
        for (i, (_, entries)) in HELP_SECTIONS.iter().enumerate() {
            acc += entries.len() + 2;
            if acc * 2 >= total {
                split = i + 1;
                break;
            }
        }
        let split = split.clamp(1, HELP_SECTIONS.len());
        (
            build_help_lines(&HELP_SECTIONS[..split]),
            build_help_lines(&HELP_SECTIONS[split..]),
        )
    } else {
        (build_help_lines(HELP_SECTIONS), Vec::new())
    }
}

pub fn help_max_scroll(metrics: TerminalMetrics) -> usize {
    let cols = metrics.cols as usize;
    let rows = metrics.rows as usize;
    if cols == 0 || rows == 0 {
        return 0;
    }
    let top = 2usize;
    let bottom = rows.saturating_sub(2);
    let capacity = bottom.saturating_sub(top);
    if capacity == 0 {
        return 0;
    }
    let (left, right) = help_columns(cols);
    left.len()
        .saturating_sub(capacity)
        .max(right.len().saturating_sub(capacity))
}

pub fn draw_help_overlay(
    out: &mut impl Write,
    metrics: TerminalMetrics,
    theme: Theme,
    scroll: usize,
) -> Result<()> {
    let cols = metrics.cols as usize;
    let rows = metrics.rows as usize;
    if cols == 0 || rows == 0 {
        return Ok(());
    }

    let bar_bg = theme.bg.mix(theme.fg, 0.10);
    let muted = theme.bg.mix(theme.fg, 0.65);
    let strong = theme.bg.mix(theme.fg, 0.92);

    execute!(
        out,
        SetBackgroundColor(to_color(theme.bg)),
        SetForegroundColor(to_color(strong)),
        MoveTo(0, 0),
        Clear(ClearType::All)
    )?;

    fill_row(out, 0, cols, bar_bg)?;
    let title = " hoja · help ";
    let title_start = cols.saturating_sub(title.chars().count()) / 2;
    put(out, 0, title_start as u16, title, strong, bar_bg)?;

    let footer_row = metrics.rows - 1;
    fill_row(out, footer_row, cols, bar_bg)?;
    let footer = " ↑/↓ scroll · ? or Esc close ";
    let footer_start = cols.saturating_sub(footer.chars().count()) / 2;
    put(out, footer_row, footer_start as u16, footer, muted, bar_bg)?;

    let top = 2usize;
    let bottom = rows.saturating_sub(2);
    let capacity = bottom.saturating_sub(top);
    if capacity == 0 {
        execute!(out, ResetColor)?;
        return Ok(());
    }

    let (left, right) = help_columns(cols);
    let offset = scroll.min(help_max_scroll(metrics));

    if right.is_empty() {
        let x = 2usize;
        let width = cols.saturating_sub(4);
        render_help_lines(
            out, top, capacity, x, width, &left, offset, strong, muted, theme.bg,
        )?;
    } else {
        let half = cols / 2;
        let x_left = 2usize;
        let w_left = half.saturating_sub(x_left + 2);
        let x_right = half + 2;
        let w_right = cols.saturating_sub(x_right + 2);
        render_help_lines(
            out, top, capacity, x_left, w_left, &left, offset, strong, muted, theme.bg,
        )?;
        render_help_lines(
            out, top, capacity, x_right, w_right, &right, offset, strong, muted, theme.bg,
        )?;
    }

    execute!(out, ResetColor)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn render_help_lines(
    out: &mut impl Write,
    top: usize,
    capacity: usize,
    x: usize,
    width: usize,
    lines: &[HelpLine<'_>],
    offset: usize,
    strong: Rgb,
    muted: Rgb,
    bg: Rgb,
) -> Result<()> {
    if width == 0 {
        return Ok(());
    }
    let visible: Vec<&HelpLine<'_>> = lines.iter().skip(offset).take(capacity).collect();
    let key_w = visible
        .iter()
        .filter_map(|line| match line {
            HelpLine::Entry(key, _) => Some(key.chars().count()),
            _ => None,
        })
        .max()
        .unwrap_or(0)
        .min(22);

    for (i, line) in visible.iter().enumerate() {
        let row = (top + i) as u16;
        match line {
            HelpLine::Gap => {}
            HelpLine::Section(name) => {
                let text = fit_cols(&sanitize(name, width), width);
                if !text.is_empty() {
                    put(out, row, x as u16, &text, strong, bg)?;
                }
            }
            HelpLine::Entry(key, desc) => {
                let k = fit_cols(&sanitize(key, key_w.max(1)), key_w.max(1));
                if !k.is_empty() {
                    put(out, row, (x + 2) as u16, &k, strong, bg)?;
                }
                let desc_x = x + 2 + key_w + 2;
                let avail = (x + width).saturating_sub(desc_x);
                if avail > 0 {
                    let d = fit_cols(&sanitize(desc, avail), avail);
                    if !d.is_empty() {
                        put(out, row, desc_x as u16, &d, muted, bg)?;
                    }
                }
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListRow {
    pub left: String,
    pub right: String,
    pub chip: Option<(String, Rgb)>,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_list_modal(
    out: &mut impl Write,
    metrics: TerminalMetrics,
    theme: Theme,
    header: &str,
    rows: &[ListRow],
    selected: usize,
    empty_msg: &str,
    footer: &str,
) -> Result<()> {
    let cols = metrics.cols as usize;
    let rows_n = metrics.rows as usize;
    if cols == 0 || rows_n == 0 {
        return Ok(());
    }

    let bar_bg = theme.bg.mix(theme.fg, 0.10);
    let muted = theme.bg.mix(theme.fg, 0.65);
    let strong = theme.bg.mix(theme.fg, 0.92);
    let sel_bg = theme.bg.mix(theme.fg, 0.18);

    execute!(
        out,
        SetBackgroundColor(to_color(theme.bg)),
        SetForegroundColor(to_color(strong)),
        MoveTo(0, 0),
        Clear(ClearType::All)
    )?;

    fill_row(out, 0, cols, bar_bg)?;
    let head = fit_cols(
        &sanitize(header, cols.saturating_sub(2)),
        cols.saturating_sub(2),
    );
    if !head.is_empty() {
        put(out, 0, 1, &head, strong, bar_bg)?;
    }

    let footer_row = metrics.rows - 1;
    if footer_row > 0 {
        fill_row(out, footer_row, cols, bar_bg)?;
        let foot = fit_cols(
            &sanitize(footer, cols.saturating_sub(2)),
            cols.saturating_sub(2),
        );
        if !foot.is_empty() {
            put(out, footer_row, 1, &foot, muted, bar_bg)?;
        }
    }

    let top = 2usize;
    let bottom = rows_n.saturating_sub(2);
    let capacity = bottom.saturating_sub(top).max(1);

    if rows.is_empty() {
        if capacity > 0 {
            let msg = fit_cols(
                &sanitize(empty_msg, cols.saturating_sub(4)),
                cols.saturating_sub(4),
            );
            if !msg.is_empty() {
                let msg_row = top + capacity / 2;
                if msg_row < bottom {
                    let msg_col = cols.saturating_sub(msg.chars().count()) / 2;
                    put(out, msg_row as u16, msg_col as u16, &msg, muted, theme.bg)?;
                }
            }
        }
        execute!(out, ResetColor)?;
        return Ok(());
    }

    let selected = selected.min(rows.len() - 1);
    let start = selected
        .saturating_sub(capacity / 2)
        .min(rows.len().saturating_sub(capacity));

    for (i, item) in rows.iter().skip(start).take(capacity).enumerate() {
        let abs = start + i;
        let active = abs == selected;
        let row = (top + i) as u16;
        let bg = if active {
            fill_row(out, row, cols, sel_bg)?;
            sel_bg
        } else {
            theme.bg
        };
        let fg = if active { theme.fg } else { strong };
        let right_fg = if active { theme.fg } else { muted };

        let mut col = 1usize;

        if let Some((chip, rgb)) = &item.chip {
            let label = format!(" {} ", fit_cols(&sanitize(chip, 12), 12));
            let len = label.chars().count();
            if col + len + 1 < cols {
                put(
                    out,
                    row,
                    col as u16,
                    &label,
                    chip_foreground(*rgb, theme),
                    *rgb,
                )?;
                col += len + 1;
            }
        }

        let right = fit_cols(&sanitize(&item.right, cols / 2), cols / 2);
        let right_len = right.chars().count();
        let right_col = if right_len > 0 {
            cols.saturating_sub(right_len + 1).max(col + 1)
        } else {
            cols
        };

        let left_avail = right_col.saturating_sub(col + 2);
        let left = fit_cols(&sanitize(&item.left, left_avail), left_avail);
        if !left.is_empty() {
            put(out, row, col as u16, &left, fg, bg)?;
        }

        if right_len > 0 && right_col > col && right_col + right_len <= cols {
            put(out, row, right_col as u16, &right, right_fg, bg)?;
        }
    }

    execute!(out, ResetColor)?;
    Ok(())
}

fn chip_foreground(chip: Rgb, theme: Theme) -> Rgb {
    let luminance = 0.299 * chip.r as f32 + 0.587 * chip.g as f32 + 0.114 * chip.b as f32;
    if luminance > 150.0 {
        theme.bg
    } else {
        theme.fg
    }
}

fn to_color(c: Rgb) -> Color {
    Color::Rgb {
        r: c.r,
        g: c.g,
        b: c.b,
    }
}

fn fill_row(out: &mut impl Write, row: u16, cols: usize, bg: Rgb) -> Result<()> {
    if cols == 0 {
        return Ok(());
    }
    execute!(
        out,
        MoveTo(0, row),
        SetBackgroundColor(to_color(bg)),
        SetForegroundColor(to_color(bg))
    )?;
    out.write_all(" ".repeat(cols).as_bytes())?;
    Ok(())
}

fn fill_span(out: &mut impl Write, row: u16, col: u16, cols: usize, bg: Rgb) -> Result<()> {
    if cols == 0 {
        return Ok(());
    }
    execute!(
        out,
        MoveTo(col, row),
        SetBackgroundColor(to_color(bg)),
        SetForegroundColor(to_color(bg))
    )?;
    out.write_all(" ".repeat(cols).as_bytes())?;
    Ok(())
}

fn put(out: &mut impl Write, row: u16, col: u16, text: &str, fg: Rgb, bg: Rgb) -> Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    execute!(
        out,
        MoveTo(col, row),
        SetBackgroundColor(to_color(bg)),
        SetForegroundColor(to_color(fg))
    )?;
    out.write_all(text.as_bytes())?;
    Ok(())
}

pub struct AnnotCard<'a> {
    pub kind_label: &'a str,
    pub color_name: &'a str,
    pub color_rgb: Rgb,
    pub page_1: i32,
    pub quote: &'a str,
    pub note: &'a str,
    pub read_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CardStyle {
    Label,
    Quote,
    Body,
}

#[derive(Debug, Clone)]
struct CardLine {
    text: String,
    fg: Rgb,
    style: CardStyle,
}

#[allow(dead_code)]
pub fn draw_annot_card(
    out: &mut impl Write,
    metrics: TerminalMetrics,
    theme: Theme,
    card: &AnnotCard<'_>,
) -> Result<()> {
    draw_annot_card_ex(out, metrics, theme, card, None, None)
}

#[allow(dead_code)]
pub fn draw_annot_card_ex(
    out: &mut impl Write,
    metrics: TerminalMetrics,
    theme: Theme,
    card: &AnnotCard<'_>,
    author: Option<&str>,
    batch: Option<&str>,
) -> Result<()> {
    let cols = metrics.cols as usize;
    let rows_n = metrics.rows as usize;
    if cols == 0 || rows_n == 0 {
        return Ok(());
    }

    let bar_bg = theme.bg.mix(theme.fg, 0.10);
    let muted = theme.bg.mix(theme.fg, 0.65);
    let strong = theme.bg.mix(theme.fg, 0.92);

    execute!(
        out,
        SetBackgroundColor(to_color(theme.bg)),
        SetForegroundColor(to_color(strong)),
        MoveTo(0, 0),
        Clear(ClearType::All)
    )?;

    let width = cols.saturating_sub(4).min(ANNOT_CARD_MAX_COLS);
    let x = cols.saturating_sub(width) / 2;

    fill_row(out, 0, cols, bar_bg)?;
    let chip = fit_cols(&format!(" {} ", sanitize(card.kind_label, 16)), cols - x);
    if !chip.is_empty() {
        put(
            out,
            0,
            x as u16,
            &chip,
            chip_foreground(card.color_rgb, theme),
            card.color_rgb,
        )?;
        let mut meta = format!("p {} · {}", card.page_1, sanitize(card.color_name, 16));
        if let Some(agent_name) = author {
            meta.push_str(" · agent ");
            meta.push_str(&sanitize(agent_name, 24));
            if let Some(batch) = batch {
                let batch = sanitize(batch, 16);
                if !batch.is_empty() {
                    meta.push_str(" · ");
                    meta.push_str(&batch);
                }
            }
        }
        if card.read_only {
            meta.push_str(" · read-only");
        }
        let meta_col = x + chip.chars().count() + 2;
        let meta_avail = cols.saturating_sub(meta_col + 1);
        if meta_avail > 0 {
            let meta = fit_cols(&sanitize(&meta, meta_avail), meta_avail);
            if !meta.is_empty() {
                put(out, 0, meta_col as u16, &meta, strong, bar_bg)?;
            }
        }
    }

    if rows_n > 1 {
        let footer_row = metrics.rows - 1;
        fill_row(out, footer_row, cols, bar_bg)?;
        let footer = if author.is_some() {
            if card.read_only {
                " y copy · Esc close "
            } else {
                " k keep · e edit · d delete · 1-4 color · y copy · Esc close "
            }
        } else if card.read_only {
            " y copy · Esc close "
        } else {
            " e edit note · d delete · 1-4 color · y copy · Esc close "
        };
        let footer = fit_cols(&sanitize(footer, cols), cols);
        if !footer.is_empty() {
            let footer_start = cols.saturating_sub(footer.chars().count()) / 2;
            put(out, footer_row, footer_start as u16, &footer, muted, bar_bg)?;
        }
    }

    let inner = width.saturating_sub(2);
    let top = 2usize;
    let capacity = rows_n.saturating_sub(2).saturating_sub(top);
    if inner >= 4 && capacity > 0 {
        let has_quote = !sanitize_multiline(card.quote).trim().is_empty();
        let has_note = !sanitize_multiline(card.note).trim().is_empty();

        let mut lines: Vec<CardLine> = Vec::new();
        if has_quote {
            lines.push(CardLine {
                text: "Quote".to_string(),
                fg: muted,
                style: CardStyle::Label,
            });
            let budget = capacity.saturating_sub(3).max(1);
            for text in wrap_text(card.quote, inner, budget) {
                lines.push(CardLine {
                    text,
                    fg: muted,
                    style: CardStyle::Quote,
                });
            }
            lines.push(CardLine {
                text: String::new(),
                fg: muted,
                style: CardStyle::Label,
            });
        }
        lines.push(CardLine {
            text: "Note".to_string(),
            fg: muted,
            style: CardStyle::Label,
        });

        let budget = capacity.saturating_sub(lines.len()).max(1);
        let body_fg = if has_note { theme.fg } else { muted };
        let body: Vec<String> = if has_note {
            wrap_text(card.note, inner, budget)
        } else {
            wrap_text(NOTE_PLACEHOLDER, inner, budget)
        };
        for text in body {
            lines.push(CardLine {
                text,
                fg: body_fg,
                style: CardStyle::Body,
            });
        }
        lines.truncate(capacity);

        let first = top + capacity.saturating_sub(lines.len()) / 2;
        for (i, line) in lines.iter().enumerate() {
            let row = (first + i) as u16;
            let text = fit_cols(&line.text, inner);
            match line.style {
                CardStyle::Label => put(out, row, x as u16, &text, line.fg, theme.bg)?,
                CardStyle::Quote => {
                    put(out, row, x as u16, "▎ ", card.color_rgb, theme.bg)?;
                    put(out, row, (x + 2) as u16, &text, line.fg, theme.bg)?;
                }
                CardStyle::Body => put(out, row, (x + 2) as u16, &text, line.fg, theme.bg)?,
            }
        }
    }

    execute!(out, ResetColor)?;
    Ok(())
}

fn wrap_text(s: &str, max_cols: usize, max_lines: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if max_cols == 0 || max_lines == 0 {
        return out;
    }
    let clean = sanitize_multiline(s);
    let mut line: Vec<char> = Vec::new();
    for hard in clean.split('\n') {
        for word in hard.split_whitespace() {
            let chars: Vec<char> = word.chars().collect();
            if !line.is_empty() && line.len() + 1 + chars.len() > max_cols {
                out.push(line.iter().collect());
                line.clear();
                if out.len() >= max_lines {
                    return out;
                }
            }
            if !line.is_empty() {
                line.push(' ');
            }
            for ch in chars {
                if line.len() == max_cols {
                    out.push(line.iter().collect());
                    line.clear();
                    if out.len() >= max_lines {
                        return out;
                    }
                }
                line.push(ch);
            }
        }
        if !line.is_empty() {
            out.push(line.iter().collect());
            line.clear();
            if out.len() >= max_lines {
                return out;
            }
        }
    }
    out
}

pub const RAIL_SHOW_COLS: u16 = 140;
pub const RAIL_HIDE_COLS: u16 = 130;
pub const RAIL_WIDTH_COLS: u16 = 28;

#[allow(dead_code)]
pub fn effective_rail_cols(cols: u16, pinned: bool, currently_visible: bool) -> u16 {
    if !pinned {
        return 0;
    }
    if currently_visible {
        if cols >= RAIL_HIDE_COLS {
            RAIL_WIDTH_COLS
        } else {
            0
        }
    } else if cols >= RAIL_SHOW_COLS {
        RAIL_WIDTH_COLS
    } else {
        0
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RailDocItem {
    pub title: String,
    pub progress: String,
    pub badge: String,
    pub active: bool,
    pub unseen: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RailOutlineItem {
    pub title: String,
    pub depth: usize,
    pub active: bool,
}

#[allow(dead_code)]
#[allow(clippy::too_many_arguments)]
pub fn draw_rail(
    out: &mut impl Write,
    metrics: TerminalMetrics,
    theme: Theme,
    rail_cols: u16,
    stack_name: &str,
    docs: &[RailDocItem],
    outline: &[RailOutlineItem],
    focused: bool,
    selected_doc: usize,
) -> Result<()> {
    let rows_n = metrics.rows as usize;
    if rail_cols == 0 || rows_n == 0 {
        return Ok(());
    }
    let canvas_rows = rows_n.saturating_sub(1);
    let width = rail_cols as usize;
    let inner = width.saturating_sub(1);
    if canvas_rows == 0 || inner < 6 {
        return Ok(());
    }

    let surface = theme.bg.mix(theme.fg, 0.04);
    let muted = theme.bg.mix(theme.fg, 0.55);
    let strong = theme.bg.mix(theme.fg, 0.92);
    let sel_bg = surface.mix(theme.fg, if focused { 0.14 } else { 0.08 });
    let divider = theme.bg.mix(theme.fg, if focused { 0.35 } else { 0.16 });

    for row in 0..canvas_rows {
        fill_span(out, row as u16, 0, width, surface)?;
        put(out, row as u16, (width - 1) as u16, "│", divider, surface)?;
    }

    let count = fit_cols(&sanitize(&docs.len().to_string(), 6), 6);
    let count_len = count.chars().count();
    let name_avail = inner.saturating_sub(count_len + 2).max(1);
    let name = fit_cols(&sanitize(stack_name, name_avail).to_uppercase(), name_avail);
    if !name.is_empty() {
        put(out, 0, 1, &name, strong, surface)?;
    }
    if count_len > 0 && inner > count_len {
        put(out, 0, (inner - count_len) as u16, &count, muted, surface)?;
    }

    let body_rows = canvas_rows - 1;
    let docs_cap = if docs.is_empty() {
        0
    } else {
        ((body_rows * 55) / 100)
            .max(1)
            .min(body_rows)
            .min(docs.len())
    };
    let doc_start = if docs.len() > docs_cap {
        let anchor = docs
            .iter()
            .position(|doc| doc.active)
            .unwrap_or_else(|| selected_doc.min(docs.len() - 1));
        anchor
            .saturating_sub(docs_cap / 2)
            .min(docs.len() - docs_cap)
    } else {
        0
    };

    let mut row = 1usize;
    for (i, doc) in docs.iter().skip(doc_start).take(docs_cap).enumerate() {
        let abs = doc_start + i;
        let selected = doc.active || (focused && abs == selected_doc);
        let bg = if selected { sel_bg } else { surface };
        if selected {
            fill_span(out, row as u16, 0, inner, bg)?;
        }
        let (marker, marker_fg) = if doc.active {
            ("▸", strong)
        } else if doc.unseen {
            ("*", muted)
        } else {
            (" ", muted)
        };
        put(out, row as u16, 1, marker, marker_fg, bg)?;

        let progress = fit_cols(&sanitize(&doc.progress, 10), 10);
        let badge = fit_cols(&sanitize(&doc.badge, 10), 10);
        let mut right = progress;
        if !badge.is_empty() {
            if !right.is_empty() {
                right.push_str("  ");
            }
            right.push_str(&badge);
        }
        let right = fit_cols(&right, inner.saturating_sub(4));
        let right_len = display_width(&right);
        let title_col = 3usize;
        let title_avail = inner.saturating_sub(title_col + right_len + 1);
        let fg = if doc.active {
            theme.fg
        } else if doc.unseen {
            strong
        } else {
            muted
        };
        if title_avail >= 2 {
            let title = fit_cols(&sanitize(&doc.title, title_avail), title_avail);
            if !title.is_empty() {
                put(out, row as u16, title_col as u16, &title, fg, bg)?;
            }
        }
        if right_len > 0 && right_len < inner {
            put(
                out,
                row as u16,
                (inner - right_len) as u16,
                &right,
                muted,
                bg,
            )?;
        }
        row += 1;
    }

    if row < canvas_rows {
        let hairline = "─".repeat(inner);
        put(out, row as u16, 0, &hairline, divider, surface)?;
        let label = fit_cols(" OUTLINE ", inner);
        put(out, row as u16, 0, &label, strong, surface)?;
        row += 1;
    }

    let outline_rows = canvas_rows.saturating_sub(row);
    if outline_rows > 0 {
        if outline.is_empty() {
            let text = fit_cols(&sanitize("(no outline)", inner - 1), inner - 1);
            if !text.is_empty() {
                put(out, row as u16, 1, &text, muted, surface)?;
            }
        } else {
            let anchor = outline.iter().position(|item| item.active).unwrap_or(0);
            let start = if outline.len() > outline_rows {
                anchor
                    .saturating_sub(outline_rows / 2)
                    .min(outline.len() - outline_rows)
            } else {
                0
            };
            for (i, item) in outline.iter().skip(start).take(outline_rows).enumerate() {
                let item_row = (row + i) as u16;
                let marker = if item.active { "▸" } else { " " };
                let marker_fg = if item.active { strong } else { muted };
                put(out, item_row, 1, marker, marker_fg, surface)?;
                let text_col = 2 + item.depth.min(3);
                let avail = inner.saturating_sub(text_col + 1);
                if avail < 2 {
                    continue;
                }
                let text = fit_cols(&sanitize(&item.title, avail), avail);
                if text.is_empty() {
                    continue;
                }
                let fg = if item.active { theme.fg } else { muted };
                put(out, item_row, text_col as u16, &text, fg, surface)?;
            }
        }
    }

    execute!(out, ResetColor)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn defaults(title: &str) -> StatusModel<'_> {
        StatusModel {
            title,
            page_1: 3,
            total: 12,
            zoom_pct: 100,
            fit: FitMode::Width,
            crop_on: true,
            ink: InkMode::Theme,
            view: ViewMode::Continuous,
            tool: ToolMode::Snip,
            color: HighlightColor::Amber,
            search: None,
            message: None,
            prompt: None,
        }
    }

    fn flat(segs: &[(u16, String, Tone)]) -> String {
        segs.iter().map(|(_, s, _)| s.as_str()).collect()
    }

    fn assert_sane(segs: &[(u16, String, Tone)], cols: u16) {
        let mut prev_end = 0i32;
        for (col, text, _) in segs {
            assert!(!text.is_empty(), "empty segment");
            let start = *col as i32;
            let len = text.chars().count() as i32;
            assert!(start >= prev_end, "overlap at {text:?}");
            assert!(start + len <= cols as i32, "overflow at {text:?}");
            prev_end = start + len;
        }
    }

    fn cluster_mid(segs: &[(u16, String, Tone)]) -> i32 {
        let page_idx = segs
            .iter()
            .position(|(_, _, tone)| *tone == Tone::Strong)
            .expect("page segment");
        let start = segs[page_idx].0 as i32;
        let mut end = start + segs[page_idx].1.chars().count() as i32;
        let mut i = page_idx + 1;
        while i < segs.len() && segs[i].0 as i32 <= end + 1 {
            end = segs[i].0 as i32 + segs[i].1.chars().count() as i32;
            i += 1;
        }
        (start + end) / 2
    }

    #[test]
    fn narrow_60_keeps_pill_page_help() {
        let m = defaults("attention.pdf");
        let segs = layout_status(&m, 60);
        assert_sane(&segs, 60);
        let text = flat(&segs);
        assert!(text.contains(" SNIP "), "{text:?}");
        assert!(text.contains("3/12"), "{text:?}");
        assert!(text.contains("help"), "{text:?}");
        assert!(segs.iter().any(|(_, _, tone)| *tone == Tone::Pill));
    }

    #[test]
    fn wide_160_centered_cluster() {
        let cols = 160u16;
        let m = defaults("attention is all you need");
        let segs = layout_status(&m, cols);
        assert_sane(&segs, cols);
        let mid = cluster_mid(&segs);
        let target = cols as i32 / 2;
        assert!(
            (mid - target).abs() <= 1,
            "cluster midpoint {mid} not centered on {target}"
        );
        let text = flat(&segs);
        assert!(text.contains(" SNIP "), "{text:?}");
        assert!(text.contains("3/12"), "{text:?}");
        assert!(text.contains("Tab mode · ? help"), "{text:?}");
        assert!(text.contains("attention is all you need"), "{text:?}");
    }

    #[test]
    fn defaults_hide_flags() {
        let m = defaults("attention.pdf");
        let segs = layout_status(&m, 160);
        let text = flat(&segs);
        for flag in ["fit-p", "full", "paper", "page"] {
            assert!(!text.contains(flag), "unexpected flag {flag} in {text:?}");
        }
        assert_eq!(
            segs.iter()
                .filter(|(_, _, t)| *t == Tone::Muted)
                .map(|(_, s, _)| s.as_str())
                .collect::<Vec<_>>(),
            vec!["attention.pdf", " · ", "100%", "Tab mode · ? help"],
            "no flag segment expected: {segs:?}"
        );

        let mut custom = defaults("attention.pdf");
        custom.fit = FitMode::Page;
        custom.crop_on = false;
        custom.ink = InkMode::Paper;
        custom.view = ViewMode::Single;
        let segs = layout_status(&custom, 160);
        assert_sane(&segs, 160);
        let text = flat(&segs);
        assert!(text.contains("fit-p · full · paper · page"), "{text:?}");
    }

    #[test]
    fn nonascii_title_truncates_by_chars() {
        let title = "日本語のとても長いタイトルで、これは切り詰められるべきです";
        let mut m = defaults(title);
        m.total = 128;
        let segs = layout_status(&m, 60);
        assert_sane(&segs, 60);
        let (pill_col, pill_text, pill_tone) = &segs[0];
        assert_eq!(*pill_col, 0);
        assert_eq!(*pill_tone, Tone::Pill);
        let (col, text, tone) = &segs[1];
        assert_eq!(*col as usize, pill_text.chars().count() + 2);
        assert_eq!(*tone, Tone::Muted);
        assert!(text.starts_with("日本"), "{text:?}");
        assert!(text.chars().count() <= 60);
        assert!(
            text.len() > text.chars().count(),
            "expected multibyte title"
        );
        assert!(text.ends_with('…'), "expected ellipsis, got {text:?}");

        let narrow = layout_status(&m, 26);
        assert_sane(&narrow, 26);
    }

    #[test]
    fn tiny_20_only_page() {
        let m = defaults("attention.pdf");
        let segs = layout_status(&m, 20);
        assert_sane(&segs, 20);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].1, "3/12");
        assert_eq!(segs[0].2, Tone::Strong);
        assert_eq!(segs[0].0, 8);
    }

    #[test]
    fn prompt_shows_tail() {
        let body = "lorem ipsum dolor sit amet consectetur adipiscing elit needle";
        let mut m = defaults("paper");
        m.prompt = Some(("search", body));
        let segs = layout_status(&m, 40);
        assert_sane(&segs, 40);
        let text = flat(&segs);
        assert!(text.starts_with("[search] "), "{text:?}");
        assert!(text.ends_with("needle_"), "{text:?}");
        assert!(text.chars().count() <= 40);

        let tiny = layout_status(&m, 12);
        assert_sane(&tiny, 12);
        assert!(flat(&tiny).ends_with('_'));
    }

    #[test]
    fn message_keeps_page() {
        let mut m = defaults("paper");
        m.message = Some("rendering page 4 of 12 at 200 percent zoom level");
        let segs = layout_status(&m, 50);
        assert_sane(&segs, 50);
        let (col, text, tone) = &segs[0];
        assert_eq!(*col, 1, "message should keep a 1-col left inset");
        assert_eq!(*tone, Tone::Strong);
        assert!(text.starts_with("rendering page 4"), "{text:?}");
        let last = segs.last().unwrap();
        assert_eq!(last.1, "3/12");
        assert_eq!(last.0 as usize + 4, 49, "page should end at cols - 1");
        let msg_end = *col as usize + text.chars().count();
        assert!(
            msg_end + 2 <= last.0 as usize,
            "keep 2 cols before the page: {segs:?}"
        );
    }

    #[test]
    fn three_zone_status_anchors_pill_left_centers_page_and_right_aligns_flags() {
        let mut m = defaults("attention.pdf");
        m.fit = FitMode::Page;
        m.crop_on = false;
        let segs = layout_status(&m, 160);
        assert_sane(&segs, 160);
        let text = flat(&segs);
        assert!(text.contains("3/12 · 100%"), "{text:?}");
        assert!(
            text.contains("fit-p · full · Tab mode · ? help"),
            "{text:?}"
        );

        let pill = segs
            .iter()
            .find(|(_, _, t)| *t == Tone::Pill)
            .expect("pill segment");
        assert_eq!(pill.0, 0, "pill anchors flush-left");

        let title = segs
            .iter()
            .find(|(_, s, _)| s == "attention.pdf")
            .expect("title segment");
        assert_eq!(
            title.0 as usize,
            pill.1.chars().count() + 2,
            "two spaces between pill and title: {segs:?}"
        );

        let mid = cluster_mid(&segs);
        assert!(
            (mid - 80).abs() <= 1,
            "page · zoom cluster midpoint {mid} should be dead-center at 80: {segs:?}"
        );

        let right = segs.last().expect("right segment");
        assert_eq!(right.1, "fit-p · full · Tab mode · ? help");
        assert_eq!(
            right.0 as usize + right.1.chars().count(),
            159,
            "right zone should keep 1-col right inset: {segs:?}"
        );
    }

    #[test]
    fn help_sections_keys_unique_per_section() {
        for (section, entries) in HELP_SECTIONS {
            let mut seen = HashSet::new();
            for (key, _) in *entries {
                assert!(seen.insert(*key), "duplicate key {key:?} in {section}");
            }
            assert!(!entries.is_empty(), "empty section {section}");
        }
        assert_eq!(HELP_SECTIONS.len(), 5);
    }

    #[test]
    fn help_entries_include_v030_shortcuts() {
        let mut keys: Vec<&str> = Vec::new();
        for (section, entries) in HELP_SECTIONS {
            for (key, desc) in *entries {
                assert!(
                    !key.contains('\u{2014}'),
                    "em dash in {section} key {key:?}"
                );
                assert!(
                    !desc.contains('\u{2014}'),
                    "em dash in {section} desc {desc:?}"
                );
                assert!(!desc.is_empty(), "empty desc for {section} {key:?}");
                keys.push(*key);
            }
        }
        for wanted in [";", "F", "S"] {
            assert!(keys.contains(&wanted), "missing help entry {wanted:?}");
        }
        let back = HELP_SECTIONS
            .iter()
            .flat_map(|(_, entries)| entries.iter())
            .find(|(key, _)| *key == "Backspace")
            .map(|(_, desc)| *desc)
            .expect("Backspace entry");
        assert!(back.contains("jump back"), "{back:?}");
        assert!(back.contains("across docs"), "{back:?}");

        let theme = Theme::default();
        for (cols, rows) in [(80u16, 24u16), (120, 40)] {
            let metrics = TerminalMetrics {
                cols,
                rows,
                width_px: u32::from(cols) * 10,
                height_px: u32::from(rows) * 20,
                cell_w: 10,
                cell_h: 20,
            };
            for scroll in [0, help_max_scroll(metrics)] {
                let mut out: Vec<u8> = Vec::new();
                draw_help_overlay(&mut out, metrics, theme, scroll).unwrap();
                let rendered = String::from_utf8_lossy(&out).to_string();
                let last_cell = painted_max_col(&rendered);
                assert!(
                    last_cell < cols as usize,
                    "help painted cell {last_cell} at {cols}x{rows}"
                );
                for (row_1, col_1) in csi_moves(&rendered) {
                    assert!(col_1 <= cols as usize, "help painted column {col_1}");
                    assert!(row_1 <= rows as usize, "help painted row {row_1}");
                }
            }
        }
    }

    #[test]
    fn link_hint_prompt_renders_within_cols() {
        let long = "a · a-z open · A-Z bg · Esc cancel · typed prefix keeps growing past the bar";
        for label in ["link", "[link]"] {
            for text in ["a · a-z open · A-Z bg · Esc cancel", "att", "", long] {
                for cols in [10u16, 12, 24, 30, 40, 60, 100, 160] {
                    let mut m = defaults("attention.pdf");
                    m.prompt = Some((label, text));
                    let segs = layout_status(&m, cols);
                    assert_sane(&segs, cols);
                    let rendered = flat(&segs);
                    assert!(rendered.ends_with('_'), "{rendered:?}");
                }
            }
        }

        let mut m = defaults("attention.pdf");
        m.prompt = Some(("link", "a · a-z open · A-Z bg · Esc cancel"));
        let rendered = flat(&layout_status(&m, 160));
        assert!(rendered.starts_with("[link] "), "{rendered:?}");
        assert!(rendered.contains("a-z open"), "{rendered:?}");
        assert!(rendered.contains("Esc cancel"), "{rendered:?}");
    }

    #[test]
    fn help_max_scroll_bounds_the_overlay() {
        let short = TerminalMetrics {
            cols: 60,
            rows: 14,
            width_px: 600,
            height_px: 280,
            cell_w: 10,
            cell_h: 20,
        };
        assert!(help_max_scroll(short) > 0);
        let empty = TerminalMetrics {
            cols: 0,
            rows: 0,
            width_px: 0,
            height_px: 0,
            cell_w: 1,
            cell_h: 1,
        };
        assert_eq!(help_max_scroll(empty), 0);
        let tiny = TerminalMetrics { rows: 3, ..short };
        assert_eq!(help_max_scroll(tiny), 0);
    }

    #[test]
    fn palette_blend_values() {
        let theme = Theme {
            bg: Rgb::new(0, 0, 0),
            fg: Rgb::new(255, 255, 255),
            source: crate::theme::ThemeSource::Fallback,
        };
        let p = status_palette(theme, ToolMode::Snip, HighlightColor::Amber);
        assert_eq!(p.bar_bg, Rgb::new(26, 26, 26));
        assert_eq!(p.muted, Rgb::new(166, 166, 166));
        assert_eq!(p.strong, Rgb::new(235, 235, 235));
        assert_eq!(p.pill_fg, theme.fg);
        assert_eq!(p.pill_bg, p.bar_bg.mix(theme.fg, 0.20));

        let hl = status_palette(theme, ToolMode::Highlight, HighlightColor::Sky);
        assert_eq!(hl.pill_bg, hl.bar_bg.mix(HighlightColor::Sky.rgb(), 0.35));
        let note = status_palette(theme, ToolMode::Note, HighlightColor::Rose);
        assert_eq!(
            note.pill_bg,
            note.bar_bg.mix(HighlightColor::Rose.rgb(), 0.35)
        );
        assert_ne!(hl.pill_bg, note.pill_bg);

        let read = status_palette(theme, ToolMode::Read, HighlightColor::Amber);
        assert_eq!(read.pill_bg, read.bar_bg.mix(theme.fg, 0.14));
        assert_ne!(read.pill_bg, p.pill_bg, "READ should stay calmer than SNIP");
    }

    #[test]
    fn read_pill_is_default_until_tool_changes() {
        let mut m = defaults("attention.pdf");
        m.tool = ToolMode::default();
        let text = flat(&layout_status(&m, 80));
        assert!(text.contains(" READ "), "{text:?}");
        assert!(!text.contains(" SNIP "), "{text:?}");

        m.tool = ToolMode::default().next();
        let text = flat(&layout_status(&m, 80));
        assert!(text.contains(" SNIP "), "{text:?}");
    }

    #[test]
    fn draw_functions_emit_sanitized_content() {
        let theme = Theme::default();
        let metrics = TerminalMetrics {
            cols: 120,
            rows: 30,
            width_px: 1200,
            height_px: 600,
            cell_w: 10,
            cell_h: 20,
        };

        let mut out: Vec<u8> = Vec::new();
        let mut m = defaults("\x1b]0;evil\x07attention");
        m.message = Some("\x1b[31mred\x1b[0m");
        draw_status_bar(&mut out, metrics, &m, theme).unwrap();
        let bar = String::from_utf8_lossy(&out).to_string();
        assert!(!bar.contains("evil"), "osc payload leaked: {bar:?}");
        assert!(!bar.contains("\x1b]0;"), "osc sequence leaked: {bar:?}");
        assert!(bar.contains("red"), "{bar:?}");
        assert!(bar.contains("3/12"), "{bar:?}");

        let mut out_title = Vec::new();
        let plain = defaults("\x1b]0;evil\x07attention");
        draw_status_bar(&mut out_title, metrics, &plain, theme).unwrap();
        let bar_title = String::from_utf8_lossy(&out_title).to_string();
        assert!(!bar_title.contains("evil"), "{bar_title:?}");
        assert!(bar_title.contains("attention"), "{bar_title:?}");
        assert!(bar_title.contains("Tab mode · ? help"), "{bar_title:?}");

        let mut overlay = Vec::new();
        draw_help_overlay(&mut overlay, metrics, theme, 0).unwrap();
        let help = String::from_utf8_lossy(&overlay).to_string();
        assert!(help.contains("hoja · help"), "{help:?}");
        assert!(help.contains("smooth continuous scroll"), "{help:?}");
        assert!(help.contains("Tools & Annotations"), "{help:?}");

        let mut clamped = Vec::new();
        draw_help_overlay(&mut clamped, metrics, theme, 10_000).unwrap();

        let rows = vec![ListRow {
            left: "第1章 introduction".to_string(),
            right: "p 3".to_string(),
            chip: Some(("HL".to_string(), HighlightColor::Mint.rgb())),
        }];
        let mut modal = Vec::new();
        draw_list_modal(
            &mut modal,
            metrics,
            theme,
            "Outline",
            &rows,
            0,
            "(empty)",
            "j/k move · Enter jump",
        )
        .unwrap();
        let rendered = String::from_utf8_lossy(&modal).to_string();
        assert!(rendered.contains("Outline"), "{rendered:?}");
        assert!(rendered.contains("第1章"), "{rendered:?}");
        assert!(rendered.contains("p 3"), "{rendered:?}");
        assert!(rendered.contains("j/k move"), "{rendered:?}");

        let mut empty = Vec::new();
        draw_list_modal(
            &mut empty,
            metrics,
            theme,
            "Annotations",
            &[],
            7,
            "no annotations yet",
            "q close",
        )
        .unwrap();
        let rendered = String::from_utf8_lossy(&empty).to_string();
        assert!(rendered.contains("no annotations"), "{rendered:?}");
    }

    #[test]
    fn draw_annot_card_renders_sanitized_quote_and_note() {
        let theme = Theme::default();
        let card = AnnotCard {
            kind_label: "HIGHLIGHT",
            color_name: "amber",
            color_rgb: HighlightColor::Amber.rgb(),
            page_1: 3,
            quote: "\x1b[31mfundamental\x1b[0m \x1b]0;evil\x07attention\tis all you need",
            note: "remember \x1b[2Jthis for the summary",
            read_only: false,
        };
        for (cols, rows) in [(120u16, 30u16), (48, 16)] {
            let metrics = TerminalMetrics {
                cols,
                rows,
                width_px: cols as u32 * 10,
                height_px: rows as u32 * 20,
                cell_w: 10,
                cell_h: 20,
            };
            let mut out = Vec::new();
            draw_annot_card(&mut out, metrics, theme, &card).unwrap();
            let rendered = String::from_utf8_lossy(&out).to_string();
            assert!(!rendered.contains("evil"), "{rendered:?}");
            assert!(!rendered.contains("\u{1b}]0;"), "{rendered:?}");
            assert!(rendered.contains("HIGHLIGHT"), "{rendered:?}");
            assert!(rendered.contains("p 3 · amber"), "{rendered:?}");
            assert!(rendered.contains("fundamental"), "{rendered:?}");
            assert!(rendered.contains("attention"), "{rendered:?}");
            assert!(rendered.contains("▎ "), "{rendered:?}");
            assert!(rendered.contains("remember"), "{rendered:?}");
            assert!(rendered.contains("e edit note"), "{rendered:?}");
        }

        let empty_note = AnnotCard {
            kind_label: "NOTE",
            quote: "   ",
            note: "\n\t ",
            ..card
        };
        let metrics = TerminalMetrics {
            cols: 120,
            rows: 30,
            width_px: 1200,
            height_px: 600,
            cell_w: 10,
            cell_h: 20,
        };
        let mut out = Vec::new();
        draw_annot_card(&mut out, metrics, theme, &empty_note).unwrap();
        let rendered = String::from_utf8_lossy(&out).to_string();
        assert!(rendered.contains(" NOTE "), "{rendered:?}");
        assert!(!rendered.contains("Quote"), "{rendered:?}");
        assert!(
            rendered.contains("(no note yet - press e to add)"),
            "{rendered:?}"
        );

        let read_only = AnnotCard {
            read_only: true,
            ..card
        };
        let mut out = Vec::new();
        draw_annot_card(&mut out, metrics, theme, &read_only).unwrap();
        let rendered = String::from_utf8_lossy(&out).to_string();
        assert!(rendered.contains("read-only"), "{rendered:?}");
        assert!(rendered.contains("y copy · Esc close"), "{rendered:?}");
        assert!(!rendered.contains("e edit note"), "{rendered:?}");

        let mut tiny = Vec::new();
        draw_annot_card(
            &mut tiny,
            TerminalMetrics {
                cols: 8,
                rows: 2,
                width_px: 80,
                height_px: 40,
                cell_w: 10,
                cell_h: 20,
            },
            theme,
            &card,
        )
        .unwrap();
    }

    #[test]
    fn layout_is_sane_across_widths() {
        let long_title =
            "a-very-long-paper-title-that-keeps-going-and-going-with-日本語-and-emoji-📄";
        for cols in 1..=200u16 {
            let mut m = defaults(long_title);
            m.search = Some(("gradient descent", 3, 17));
            m.fit = FitMode::Page;
            m.crop_on = false;
            m.view = ViewMode::Single;
            m.tool = ToolMode::Note;
            m.color = HighlightColor::Mint;
            m.total = 1234;
            m.page_1 = 987;
            let segs = layout_status(&m, cols);
            assert_sane(&segs, cols);

            m.search = None;
            m.fit = FitMode::Width;
            m.message = Some("a transient status message that is quite long indeed");
            assert_sane(&layout_status(&m, cols), cols);

            m.message = None;
            m.prompt = Some(("find", "needle in a haystack"));
            assert_sane(&layout_status(&m, cols), cols);
        }
    }

    fn csi_moves(rendered: &str) -> Vec<(usize, usize)> {
        let chars: Vec<char> = rendered.chars().collect();
        let mut moves = Vec::new();
        let mut i = 0;
        while i + 2 < chars.len() {
            if chars[i] == '\u{1b}' && chars[i + 1] == '[' {
                let mut j = i + 2;
                let mut first = String::new();
                while j < chars.len() && chars[j].is_ascii_digit() {
                    first.push(chars[j]);
                    j += 1;
                }
                if !first.is_empty() && j < chars.len() && chars[j] == ';' {
                    let mut k = j + 1;
                    let mut second = String::new();
                    while k < chars.len() && chars[k].is_ascii_digit() {
                        second.push(chars[k]);
                        k += 1;
                    }
                    if !second.is_empty() && k < chars.len() && chars[k] == 'H' {
                        if let (Ok(row), Ok(col)) =
                            (first.parse::<usize>(), second.parse::<usize>())
                        {
                            moves.push((row, col));
                        }
                        i = k;
                    }
                }
            }
            i += 1;
        }
        moves
    }

    #[test]
    fn effective_rail_cols_hysteresis_130_140() {
        assert_eq!(effective_rail_cols(200, false, false), 0);
        assert_eq!(effective_rail_cols(200, false, true), 0);
        assert_eq!(effective_rail_cols(135, true, false), 0);
        assert_eq!(effective_rail_cols(139, true, false), 0);
        assert_eq!(effective_rail_cols(140, true, false), RAIL_WIDTH_COLS);
        assert_eq!(effective_rail_cols(200, true, false), RAIL_WIDTH_COLS);
        assert_eq!(effective_rail_cols(135, true, true), RAIL_WIDTH_COLS);
        assert_eq!(
            effective_rail_cols(RAIL_HIDE_COLS, true, true),
            RAIL_WIDTH_COLS
        );
        assert_eq!(effective_rail_cols(129, true, true), 0);
        assert_eq!(RAIL_HIDE_COLS, 130);
        assert_eq!(RAIL_SHOW_COLS, 140);
    }

    #[test]
    fn status_ex_shows_doc_counter_unread_star_and_agent_off() {
        let m = defaults("attention.pdf");
        let ex = StatusExtras {
            doc_pos: Some((2, 4, true)),
            agent_hidden: true,
            rail_pinned: false,
            perf: Some((120, 4, "shm")),
            ..Default::default()
        };
        let segs = layout_status_ex(&m, ex, 160);
        assert_sane(&segs, 160);
        let text = flat(&segs);
        assert!(text.contains("2/4* attention.pdf"), "{text:?}");
        assert!(text.contains("120fps · 4ms · shm"), "{text:?}");
        assert!(text.contains("agent off"), "{text:?}");
        assert!(text.contains("B rail · ? help"), "{text:?}");
        let right = segs.last().expect("right segment");
        assert_eq!(right.0 as usize + right.1.chars().count(), 159);

        let plain = flat(&layout_status(&m, 160));
        assert!(!plain.contains("2/4"), "{plain:?}");
        assert!(plain.contains("Tab mode · ? help"), "{plain:?}");

        let counted = StatusExtras {
            doc_pos: Some((1, 3, false)),
            ..Default::default()
        };
        let segs = layout_status_ex(&m, counted, 100);
        assert_sane(&segs, 100);
        let text = flat(&segs);
        assert!(text.contains("1/3 attention.pdf"), "{text:?}");
        assert!(text.contains("b docs · ? help"), "{text:?}");
        assert!(!text.contains("agent off"), "{text:?}");

        let pinned = StatusExtras {
            doc_pos: Some((1, 3, false)),
            rail_pinned: true,
            ..Default::default()
        };
        assert!(
            flat(&layout_status_ex(&m, pinned, 135)).contains("B rail · ? help"),
            "pinned rail should advertise B at 135 cols"
        );

        let single = StatusExtras {
            doc_pos: Some((1, 1, true)),
            ..Default::default()
        };
        assert!(!flat(&layout_status_ex(&m, single, 160)).contains("1/1"));

        for cols in [24u16, 30, 40, 60] {
            assert_sane(&layout_status_ex(&m, ex, cols), cols);
        }
    }

    #[test]
    fn status_ex_shows_spread_and_fetching_flags() {
        let m = defaults("attention.pdf");
        let plain = flat(&layout_status(&m, 160));
        assert!(!plain.contains("2up"), "{plain:?}");
        assert!(!plain.contains("fetching"), "{plain:?}");

        let spread = StatusExtras {
            spread: true,
            ..Default::default()
        };
        let text = flat(&layout_status_ex(&m, spread, 160));
        assert!(text.contains("2up"), "{text:?}");

        let one = StatusExtras {
            fetching: 1,
            ..Default::default()
        };
        let text = flat(&layout_status_ex(&m, one, 160));
        assert!(text.contains("fetching"), "{text:?}");
        assert!(!text.contains("fetching 1"), "{text:?}");

        let three = StatusExtras {
            fetching: 3,
            ..Default::default()
        };
        let text = flat(&layout_status_ex(&m, three, 160));
        assert!(text.contains("fetching 3"), "{text:?}");

        let both = StatusExtras {
            spread: true,
            fetching: 3,
            agent_hidden: true,
            doc_pos: Some((2, 4, true)),
            ..Default::default()
        };
        let wide = flat(&layout_status_ex(&m, both, 160));
        assert!(wide.contains("2up"), "{wide:?}");
        assert!(wide.contains("fetching 3"), "{wide:?}");
        assert!(wide.contains("agent off"), "{wide:?}");
        assert!(wide.contains("2/4* attention.pdf"), "{wide:?}");

        for cols in [24u16, 30, 40, 60, 100, 160] {
            for ex in [spread, one, three, both] {
                assert_sane(&layout_status_ex(&m, ex, cols), cols);
            }
        }
    }

    #[test]
    fn annot_card_ex_shows_agent_header_and_keep_shortcut() {
        let theme = Theme::default();
        let metrics = TerminalMetrics {
            cols: 120,
            rows: 30,
            width_px: 1200,
            height_px: 600,
            cell_w: 10,
            cell_h: 20,
        };
        let card = AnnotCard {
            kind_label: "HIGHLIGHT",
            color_name: "amber",
            color_rgb: HighlightColor::Amber.rgb(),
            page_1: 3,
            quote: "quoted text",
            note: "draft note",
            read_only: false,
        };

        let mut out = Vec::new();
        draw_annot_card_ex(&mut out, metrics, theme, &card, Some("fx"), Some("b1")).unwrap();
        let rendered = String::from_utf8_lossy(&out).to_string();
        assert!(
            rendered.contains("p 3 · amber · agent fx · b1"),
            "{rendered:?}"
        );
        assert!(
            rendered.contains("k keep · e edit · d delete · 1-4 color · y copy · Esc close"),
            "{rendered:?}"
        );
        assert!(!rendered.contains("e edit note"), "{rendered:?}");

        let read_only = AnnotCard {
            read_only: true,
            ..card
        };
        let mut out = Vec::new();
        draw_annot_card_ex(&mut out, metrics, theme, &read_only, Some("codex"), None).unwrap();
        let rendered = String::from_utf8_lossy(&out).to_string();
        assert!(rendered.contains("agent codex"), "{rendered:?}");
        assert!(rendered.contains("read-only"), "{rendered:?}");
        assert!(rendered.contains("y copy · Esc close"), "{rendered:?}");
        assert!(!rendered.contains("k keep"), "{rendered:?}");

        let mut out = Vec::new();
        draw_annot_card_ex(&mut out, metrics, theme, &card, None, None).unwrap();
        let rendered = String::from_utf8_lossy(&out).to_string();
        assert!(rendered.contains("e edit note"), "{rendered:?}");
        assert!(!rendered.contains("· agent "), "{rendered:?}");

        let mut out = Vec::new();
        draw_annot_card_ex(
            &mut out,
            metrics,
            theme,
            &card,
            Some("\x1b]0;evil\x07fx"),
            None,
        )
        .unwrap();
        let rendered = String::from_utf8_lossy(&out).to_string();
        assert!(!rendered.contains("evil"), "{rendered:?}");
        assert!(!rendered.contains("\u{1b}]0;"), "{rendered:?}");
    }

    fn painted_max_col(rendered: &str) -> usize {
        let chars: Vec<char> = rendered.chars().collect();
        let mut col = 0usize;
        let mut max_index = 0usize;
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '\u{1b}' && chars.get(i + 1) == Some(&'[') {
                let mut j = i + 2;
                let mut first = String::new();
                while j < chars.len() && chars[j].is_ascii_digit() {
                    first.push(chars[j]);
                    j += 1;
                }
                let mut second = String::new();
                if chars.get(j) == Some(&';') {
                    let mut k = j + 1;
                    while k < chars.len() && chars[k].is_ascii_digit() {
                        second.push(chars[k]);
                        k += 1;
                    }
                    j = k;
                }
                while j < chars.len() && !(0x40..=0x7e).contains(&(chars[j] as u32)) {
                    j += 1;
                }
                if j >= chars.len() {
                    break;
                }
                if chars[j] == 'H' && !second.is_empty() {
                    col = second.parse::<usize>().unwrap_or(1).saturating_sub(1);
                }
                i = j + 1;
                continue;
            }
            let width = crate::term_text::char_display_width(chars[i]);
            if width > 0 {
                max_index = max_index.max(col + width - 1);
            }
            col += width;
            i += 1;
        }
        max_index
    }

    #[test]
    fn draw_rail_clips_cjk_titles_within_rail_cols() {
        let theme = Theme::default();
        let metrics = TerminalMetrics {
            cols: 160,
            rows: 24,
            width_px: 1600,
            height_px: 480,
            cell_w: 10,
            cell_h: 20,
        };
        let docs = vec![
            RailDocItem {
                title: "日本語のとても長い論文タイトルでこれはあふれるはず".to_string(),
                progress: "12/128".to_string(),
                badge: "* fx".to_string(),
                active: true,
                unseen: false,
            },
            RailDocItem {
                title: "가나다라마바사아자차카타파하한글제목".to_string(),
                progress: "새".to_string(),
                badge: "메모".to_string(),
                active: false,
                unseen: true,
            },
        ];
        let outline: Vec<RailOutlineItem> = (0..12)
            .map(|i| RailOutlineItem {
                title: format!("第{i}章 とても長いセクション名"),
                depth: i % 4,
                active: i == 7,
            })
            .collect();

        for focused in [false, true] {
            let mut out: Vec<u8> = Vec::new();
            draw_rail(
                &mut out,
                metrics,
                theme,
                RAIL_WIDTH_COLS,
                "日本語スタック",
                &docs,
                &outline,
                focused,
                1,
            )
            .unwrap();
            let rendered = String::from_utf8_lossy(&out).to_string();
            assert!(rendered.contains('│'), "{rendered:?}");
            let last_cell = painted_max_col(&rendered);
            assert!(
                last_cell < RAIL_WIDTH_COLS as usize,
                "painted cell {last_cell} crossed the rail divider at {}",
                RAIL_WIDTH_COLS - 1
            );
            assert_eq!(
                last_cell,
                RAIL_WIDTH_COLS as usize - 1,
                "rail should use its full width: {rendered:?}"
            );
        }
    }

    #[test]
    fn draw_rail_stays_within_rail_cols_and_sanitizes() {
        let theme = Theme::default();
        let metrics = TerminalMetrics {
            cols: 160,
            rows: 32,
            width_px: 1600,
            height_px: 640,
            cell_w: 10,
            cell_h: 20,
        };
        let docs = vec![
            RailDocItem {
                title: "\x1b]0;evil\x07attention is all you need".to_string(),
                progress: "3/15".to_string(),
                badge: "* fx".to_string(),
                active: true,
                unseen: false,
            },
            RailDocItem {
                title: "bert\tpaper".to_string(),
                progress: "new".to_string(),
                badge: String::new(),
                active: false,
                unseen: true,
            },
        ];
        let outline = vec![
            RailOutlineItem {
                title: "\x1b[31mintroduction\x1b[0m".to_string(),
                depth: 0,
                active: false,
            },
            RailOutlineItem {
                title: "methods".to_string(),
                depth: 2,
                active: true,
            },
            RailOutlineItem {
                title: "日本語の章".to_string(),
                depth: 9,
                active: false,
            },
        ];

        let mut out: Vec<u8> = Vec::new();
        draw_rail(
            &mut out,
            metrics,
            theme,
            RAIL_WIDTH_COLS,
            "papers",
            &docs,
            &outline,
            true,
            1,
        )
        .unwrap();
        let rendered = String::from_utf8_lossy(&out).to_string();
        assert!(!rendered.contains("evil"), "{rendered:?}");
        assert!(!rendered.contains("\u{1b}]0;"), "{rendered:?}");
        assert!(!rendered.contains("\u{1b}[31m"), "{rendered:?}");
        assert!(rendered.contains("PAPERS"), "{rendered:?}");
        assert!(rendered.contains("attention is"), "{rendered:?}");
        assert!(rendered.contains("3/15"), "{rendered:?}");
        assert!(rendered.contains("OUTLINE"), "{rendered:?}");
        assert!(rendered.contains("introduction"), "{rendered:?}");
        assert!(rendered.contains('│'), "{rendered:?}");

        let moves = csi_moves(&rendered);
        assert!(!moves.is_empty(), "rail produced no cursor moves");
        for (row_1, col_1) in moves {
            assert!(
                col_1 <= RAIL_WIDTH_COLS as usize,
                "rail painted column {col_1}"
            );
            assert!(
                row_1 <= (metrics.rows - 1) as usize,
                "rail painted row {row_1}"
            );
        }

        let mut empty: Vec<u8> = Vec::new();
        draw_rail(
            &mut empty,
            metrics,
            theme,
            RAIL_WIDTH_COLS,
            "",
            &[],
            &[],
            false,
            0,
        )
        .unwrap();
        let rendered = String::from_utf8_lossy(&empty).to_string();
        assert!(rendered.contains("(no outline)"), "{rendered:?}");

        let mut zero: Vec<u8> = Vec::new();
        draw_rail(
            &mut zero, metrics, theme, 0, "papers", &docs, &outline, false, 0,
        )
        .unwrap();
        assert!(zero.is_empty());
    }
}
