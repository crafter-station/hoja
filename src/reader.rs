use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Result, anyhow, bail};
use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::event::{
    self, DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
    MouseButton, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use pdfium_render::prelude::PdfDocument;

use crate::annotations::{self, AnnotKind, AnnotStyle, Annotation, AnnotationStore, HUMAN_LAYER};
use crate::cancel::CancelToken;
use crate::ctl::{self, CtlRequest, CtlResponse, CtlServer, LiveReaderEntry};
use crate::doc::{
    OutlineEntry, PageLink, PdfEngine, RenderedPage, SearchBudget, SearchHit, bounding_norm_rect,
    cached_doc_title, extract_page_arxiv_mentions, extract_page_links,
    extract_text_in_cropped_rect, hit_snippet, link_target_at_cropped_pixel,
    load_or_compute_doc_meta, load_or_compute_doc_meta_with_title, page_dimensions_pt,
    render_page_fitted, render_region_paper_2x, search_document, search_document_limited,
    select_text_between_cropped_pixels,
};
use crate::fetch_worker::{
    FetchDone, FetchWorker, OpenExtras, OpenIntent, Resolver, SubmitOutcome,
};
use crate::handoff::{copy_to_clipboard, handoff_root_dir, write_handoff_bundle};
use crate::hints::{self, HintInput};
use crate::history::{self, BackAction, GlobalHistory, GlobalJump, HistoryEntry};
use crate::kitty::{
    KittyPresenter, KittyTransport, PreparedTransmit, TerminalMetrics, clear_all_images,
    delete_image, prepare_transmit_rgba, probe_kitty_transport,
};
use crate::layout::{CropBox, DocCrops, FitMode, NormRect};
use crate::links::{self, LinkAction, LinkClass};
use crate::modes::{HighlightColor, SPREAD_MIN_COLS, SpreadMode, ToolMode, ViewMode};
use crate::opener::open_external_url;
use crate::recolor::{InkMode, PixelRect, recolor_page_rgba};
use crate::scroll::{
    Overlay, PageCache, RenderKey, ScrollAnchor, StripLayout, StyledOverlay, badge_norm_rect,
    composite_viewport_styled, strip_colors,
};
use crate::shelf::{self, StackEntry};
use crate::source::{ResolveOptions, ResolvedSource, resolve_source, resolve_source_with};
use crate::state::{DocState, load_state, save_state, state_dir};
use crate::term_text;
use crate::theme::{Rgb, Theme, ThemeSource, probe_theme};
use crate::ui::{
    AnnotCard, ListRow, RAIL_SHOW_COLS, RailDocItem, RailOutlineItem, StatusExtras, StatusModel,
    draw_annot_card_ex, draw_help_overlay, draw_list_modal, draw_rail, draw_status_bar_ex,
    effective_rail_cols, help_max_scroll,
};

const WATCH_POLL_MS: u64 = 350;
const ANNOT_POLL_MS: u64 = 350;
const MAX_CTL_PER_TICK: usize = 2;
const NOTE_EDITOR_BUSY: &str = "note editor active; finish or cancel note first";
const HUMAN_FILL_PCT: u16 = 28;
const AGENT_FILL_PCT: u16 = 18;

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> Result<Self> {
        enable_raw_mode()?;
        let mut out = io::stdout();
        execute!(
            out,
            EnterAlternateScreen,
            Hide,
            EnableMouseCapture,
            EnableFocusChange,
            EnableBracketedPaste
        )?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut out = io::stdout();
        let _ = clear_all_images(&mut out);
        let _ = execute!(
            out,
            DisableBracketedPaste,
            DisableFocusChange,
            DisableMouseCapture,
            Show,
            LeaveAlternateScreen
        );
        let _ = disable_raw_mode();
    }
}

#[derive(Debug)]
enum NoteTarget {
    New {
        doc_key: String,
        page: i32,
        rect: NormRect,
        rects: Vec<NormRect>,
        quote: String,
    },
    Edit {
        doc_key: String,
        id: u64,
    },
}

#[derive(Clone)]
struct VisibleHint {
    label: String,
    page: usize,
    rect: NormRect,
    class: LinkClass,
    action: LinkAction,
}

#[derive(Debug, Clone)]
struct StackHit {
    doc: usize,
    state_key: String,
    title: String,
    page: usize,
    norm_y: f32,
    snippet: String,
}

struct StackSearchResult {
    hits: Vec<StackHit>,
    truncated: bool,
    searched: usize,
    skipped: usize,
}

enum Mode {
    Reading,
    SearchInput {
        query: String,
    },
    Outline {
        filter: String,
        selected: usize,
    },
    Help {
        scroll: usize,
    },
    NoteInput {
        target: NoteTarget,
        text: String,
    },
    LinkHints {
        typed: String,
        hints: Vec<VisibleHint>,
        anchor: (u32, u64, u32, u32, u32),
    },
    Annotations {
        filter: String,
        filtering: bool,
        selected: usize,
        author_filter: AuthorFilter,
        confirm_delete: Option<(String, u64)>,
    },
    AnnotView {
        doc_key: String,
        layer: String,
        id: u64,
    },
    Docs {
        filter: String,
        selected: usize,
    },
    StackAnnotations {
        selected: usize,
    },
    StackSearch {
        query: String,
        editing: bool,
        rows: Vec<StackHit>,
        selected: usize,
        status: String,
    },
}

struct DragState {
    page: usize,
    doc_gen: u32,
    start_doc: (u32, u64),
    cur_doc: (u32, u64),
}

#[derive(Debug, Clone, PartialEq)]
struct TextSelection {
    doc_gen: u32,
    page: usize,
    rects: Vec<NormRect>,
    text: String,
}

struct GpuStrip {
    image_id: u32,
    y0: u64,
    height: u32,
    width: u32,
    scroll_x: u32,
    doc_gen: u32,
    content_sig: u64,
}

struct StripJob {
    strip: GpuStrip,
    seq: u64,
    transport: KittyTransport,
    layout: StripLayout,
    pages: Vec<(usize, std::sync::Arc<RenderedPage>, CropBox)>,
    colors: crate::scroll::StripColors,
    overlays: Vec<StyledOverlay>,
}

struct ReadyStrip {
    strip: GpuStrip,
    prepared: PreparedTransmit,
}

struct StripWorker {
    tx: std::sync::mpsc::SyncSender<StripJob>,
    rx: std::sync::mpsc::Receiver<Option<ReadyStrip>>,
    busy: bool,
}

impl StripWorker {
    fn spawn() -> Self {
        let (job_tx, job_rx) = std::sync::mpsc::sync_channel::<StripJob>(1);
        let (res_tx, res_rx) = std::sync::mpsc::channel::<Option<ReadyStrip>>();
        let _ = std::thread::Builder::new()
            .name("hoja-strip".to_string())
            .spawn(move || {
                let mut buf: Vec<u8> = Vec::new();
                while let Ok(job) = job_rx.recv() {
                    let page_px = |page: usize| -> Option<&RenderedPage> {
                        job.pages
                            .iter()
                            .find(|(idx, _, _)| *idx == page)
                            .map(|(_, arc, _)| arc.as_ref())
                    };
                    let crop_for = |page: usize| -> CropBox {
                        job.pages
                            .iter()
                            .find(|(idx, _, _)| *idx == page)
                            .map(|(_, _, c)| *c)
                            .unwrap_or_else(CropBox::full)
                    };
                    composite_viewport_styled(
                        &mut buf,
                        job.strip.width,
                        job.strip.height,
                        &job.layout,
                        job.strip.y0,
                        job.strip.scroll_x,
                        &page_px,
                        &crop_for,
                        job.colors,
                        &job.overlays,
                    );
                    let res = prepare_transmit_rgba(
                        job.transport,
                        job.strip.image_id,
                        job.seq,
                        &buf,
                        job.strip.width,
                        job.strip.height,
                    )
                    .ok()
                    .map(|prepared| ReadyStrip {
                        strip: job.strip,
                        prepared,
                    });
                    if res_tx.send(res).is_err() {
                        break;
                    }
                }
            });
        Self {
            tx: job_tx,
            rx: res_rx,
            busy: false,
        }
    }

    fn poll_ready(&mut self) -> Option<Option<ReadyStrip>> {
        match self.rx.try_recv() {
            Ok(ready) => {
                self.busy = false;
                Some(ready)
            }
            Err(_) => None,
        }
    }

    fn is_busy(&self) -> bool {
        self.busy
    }

    fn submit(&mut self, job: StripJob) -> bool {
        if self.busy {
            return false;
        }
        match self.tx.try_send(job) {
            Ok(()) => {
                self.busy = true;
                true
            }
            Err(_) => false,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_strip_sig(
    fit_mode: FitMode,
    crop_enabled: bool,
    ink_mode: InkMode,
    zoom_milli: u32,
    theme: Theme,
    view_mode: ViewMode,
    single_page: usize,
    rail_cols: u16,
    total_h: u64,
    agent_hidden: bool,
    search_query: &str,
    active_hit: usize,
    search_hits_len: usize,
    store: &AnnotationStore,
    agent_stores: &[(String, AnnotationStore)],
    dragging: bool,
    link_hints_sig: u64,
    dual_spread: bool,
    page_view_w: u32,
    selection_sig: u64,
) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    std::mem::discriminant(&fit_mode).hash(&mut h);
    crop_enabled.hash(&mut h);
    std::mem::discriminant(&ink_mode).hash(&mut h);
    zoom_milli.hash(&mut h);
    (
        theme.bg.r, theme.bg.g, theme.bg.b, theme.fg.r, theme.fg.g, theme.fg.b,
    )
        .hash(&mut h);
    std::mem::discriminant(&view_mode).hash(&mut h);
    single_page.hash(&mut h);
    rail_cols.hash(&mut h);
    total_h.hash(&mut h);
    agent_hidden.hash(&mut h);
    search_query.hash(&mut h);
    active_hit.hash(&mut h);
    search_hits_len.hash(&mut h);
    dragging.hash(&mut h);
    link_hints_sig.hash(&mut h);
    dual_spread.hash(&mut h);
    page_view_w.hash(&mut h);
    selection_sig.hash(&mut h);
    store.items.len().hash(&mut h);
    for a in &store.items {
        (
            a.id,
            a.page,
            a.updated_ms,
            a.color.as_str(),
            a.style.as_str(),
        )
            .hash(&mut h);
    }
    if !agent_hidden {
        agent_stores.len().hash(&mut h);
        for (layer, s) in agent_stores {
            layer.hash(&mut h);
            s.items.len().hash(&mut h);
            for a in &s.items {
                (
                    a.id,
                    a.page,
                    a.updated_ms,
                    a.color.as_str(),
                    a.style.as_str(),
                )
                    .hash(&mut h);
            }
        }
    }
    h.finish()
}

fn link_hints_signature(mode: &Mode) -> u64 {
    use std::hash::{Hash, Hasher};
    let Mode::LinkHints { typed, hints, .. } = mode else {
        return 0;
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    typed.hash(&mut h);
    hints.len().hash(&mut h);
    for hint in hints {
        hint.label.hash(&mut h);
    }
    h.finish()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrollOutcome {
    Moved,
    PageNext,
    PagePrev,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AuthorFilter {
    All,
    Human,
    Agent,
}

impl AuthorFilter {
    fn next(self) -> Self {
        match self {
            Self::All => Self::Human,
            Self::Human => Self::Agent,
            Self::Agent => Self::All,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Human => "human",
            Self::Agent => "agent",
        }
    }

    fn shows_human(self) -> bool {
        !matches!(self, Self::Agent)
    }

    fn shows_agent(self) -> bool {
        !matches!(self, Self::Human)
    }
}

enum Pending {
    SwitchTo(usize),
    Jump {
        doc: usize,
        page: usize,
        y: f32,
    },
    Return {
        doc: usize,
        page: usize,
        norm_y: f32,
    },
    Swap,
    Open(String),
    CloseActive,
    Close(usize),
}

enum LinkOutcome {
    JumpTo { page: usize, norm_y: f32 },
    FocusSession(usize),
    SeenElsewhere(usize),
    Message(String),
}

enum BackStep {
    CrossDoc(HistoryEntry),
    Local,
    None,
}

struct UndoEntry {
    doc_key: String,
    layer: String,
    annot: Annotation,
}

enum DocRow {
    Open(usize),
    Target(String),
}

fn canonical_doc_identity(target: &str) -> String {
    let trimmed = target.trim();
    if let Some(id) = crate::source::extract_arxiv_id(trimmed) {
        return format!("arxiv:{id}");
    }
    if let Some(name) = Path::new(trimmed).file_name().and_then(|n| n.to_str())
        && let Some(stem) = name.strip_suffix(".pdf")
        && let Some(id) = crate::source::extract_arxiv_id(stem)
        && trimmed.contains("/hoja/arxiv/")
    {
        return format!("arxiv:{id}");
    }
    trimmed.to_string()
}

fn target_code_tag(target: &str) -> Option<String> {
    if let Some(id) = target.strip_prefix("arxiv:") {
        return Some(id.to_string());
    }
    None
}

fn looks_like_code_title(title: &str) -> bool {
    let lower = title.trim().to_ascii_lowercase();
    if lower.starts_with("arxiv:") {
        return true;
    }
    let stem = lower.strip_suffix(".pdf").unwrap_or(&lower);
    crate::source::extract_arxiv_id(stem).is_some()
}

fn cached_human_title_for_target(target: &str) -> Option<String> {
    if let Some(id) = target.strip_prefix("arxiv:") {
        let cached = crate::source::arxiv_cache_dir()
            .ok()?
            .join(format!("{id}.pdf"));
        return cached_doc_title(&cached);
    }
    let path = Path::new(target);
    if path.is_file() {
        return cached_doc_title(path);
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn docs_rows(
    sessions: &[DocSession],
    active_idx: usize,
    active_page_1: usize,
    active_notes: usize,
    shelf_dir: &Path,
    cwd: &Path,
    filter: &str,
) -> Vec<(ListRow, DocRow)> {
    let needle = filter.trim().to_lowercase();
    let matches = |text: &str| needle.is_empty() || text.to_lowercase().contains(&needle);
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut rows = Vec::new();

    for (idx, session) in sessions.iter().enumerate() {
        seen.insert(canonical_doc_identity(&session.source.state_key));
        seen.insert(canonical_doc_identity(&session.abs_path.to_string_lossy()));
        let title = session.title();
        if !matches(&title) && !matches(&session.source.state_key) {
            continue;
        }
        let marker = if idx == active_idx {
            "▸"
        } else if session.unseen_by.is_some() {
            "*"
        } else {
            " "
        };
        let notes = if idx == active_idx {
            active_notes
        } else {
            session.note_count()
        };
        let page_1 = if idx == active_idx {
            active_page_1
        } else {
            session.single_page + 1
        };
        let total = session.total_pages.max(1);
        let mut right_parts = Vec::new();
        if let Some(code) = target_code_tag(&session.source.state_key)
            && !title.contains(&code)
        {
            right_parts.push(code);
        }
        if session.loaded || idx == active_idx {
            right_parts.push(format!("{page_1}/{total}"));
        }
        if notes > 0 {
            right_parts.push(format!("{notes}n"));
        }
        rows.push((
            ListRow {
                left: format!("{marker} {title}"),
                right: right_parts.join(" · "),
                chip: Some(("open".to_string(), Rgb::new(0x89, 0xb4, 0xfa))),
            },
            DocRow::Open(idx),
        ));
    }

    for entry in shelf::load_recents(shelf_dir) {
        let ident = canonical_doc_identity(&entry.target);
        if !seen.insert(ident) {
            continue;
        }
        let display_title = if looks_like_code_title(&entry.display_title) {
            cached_human_title_for_target(&entry.target).unwrap_or(entry.display_title)
        } else {
            entry.display_title
        };
        if !matches(&display_title) && !matches(&entry.target) {
            continue;
        }
        let mut right_parts = Vec::new();
        if let Some(code) = target_code_tag(&entry.target)
            && !display_title.contains(&code)
        {
            right_parts.push(code);
        }
        right_parts.push("recent".to_string());
        right_parts.push(format!(
            "{}/{}",
            entry.page_1.max(1),
            entry.total_pages.max(1)
        ));
        rows.push((
            ListRow {
                left: format!("  {display_title}"),
                right: right_parts.join(" · "),
                chip: None,
            },
            DocRow::Target(entry.target),
        ));
    }

    for (target, raw_title) in shelf::list_local_candidates(cwd) {
        let ident = canonical_doc_identity(&target);
        if !seen.insert(ident) {
            continue;
        }
        let display_title = if looks_like_code_title(&raw_title) {
            cached_human_title_for_target(&target).unwrap_or(raw_title)
        } else {
            raw_title
        };
        if !matches(&display_title) && !matches(&target) {
            continue;
        }
        let mut right_parts = Vec::new();
        if let Some(code) = target_code_tag(&target)
            && !display_title.contains(&code)
        {
            right_parts.push(code);
        }
        right_parts.push("local".to_string());
        rows.push((
            ListRow {
                left: format!("  {display_title}"),
                right: right_parts.join(" · "),
                chip: None,
            },
            DocRow::Target(target),
        ));
    }
    rows
}

struct StackRow {
    doc: usize,
    page: i32,
    y: f32,
}

fn stack_rows(
    sessions: &[DocSession],
    active_idx: usize,
    active_human: &AnnotationStore,
    active_agents: &[(String, AnnotationStore)],
) -> Vec<(ListRow, StackRow)> {
    let mut rows = Vec::new();
    for (idx, session) in sessions.iter().enumerate() {
        let marker = if idx == active_idx { "▸" } else { " " };
        let title = session.title();
        let (human, agents) = if idx == active_idx {
            (active_human, active_agents)
        } else {
            (&session.human_store, session.agent_stores.as_slice())
        };
        let mut push = |layer: &str, annot: &Annotation| {
            let left = match annot.kind {
                AnnotKind::Note => {
                    let text = annotations::clean_note(&annot.note);
                    if text.is_empty() {
                        "(note)".to_string()
                    } else {
                        text
                    }
                }
                AnnotKind::Highlight => {
                    let quote = annotations::clean_quote(&annot.quote);
                    if quote.is_empty() {
                        "(region)".to_string()
                    } else {
                        quote
                    }
                }
            };
            rows.push((
                ListRow {
                    left: format!("{marker} {left}"),
                    right: format!("{title} · p {}", annot.page + 1),
                    chip: Some((layer.to_string(), annot.highlight_color().rgb())),
                },
                StackRow {
                    doc: idx,
                    page: annot.page.max(0),
                    y: annot.rect[1],
                },
            ));
        };
        for annot in &human.items {
            push(HUMAN_LAYER, annot);
        }
        for (slug, store) in agents {
            for annot in &store.items {
                push(slug, annot);
            }
        }
    }
    rows
}

pub(crate) fn mouse_col_to_viewport_x(
    col: u16,
    rail_cols: u16,
    cell_w: u32,
    view_w_px: u32,
) -> Option<u32> {
    if col < rail_cols {
        return None;
    }
    let x = (col - rail_cols) as u32 * cell_w + cell_w / 2;
    Some(x.min(view_w_px.saturating_sub(1)))
}

fn underline_px_for(metrics: TerminalMetrics) -> u32 {
    (metrics.cell_h / 10).clamp(2, 4)
}

fn gap_for(metrics: TerminalMetrics, mode: ViewMode) -> u32 {
    match mode {
        ViewMode::Continuous => (metrics.cell_h / 2).max(8),
        ViewMode::Single => 0,
    }
}

fn gap_for_session(metrics: TerminalMetrics, mode: ViewMode, seamless: bool) -> u32 {
    if seamless { 0 } else { gap_for(metrics, mode) }
}

const SEAMLESS_CROP_LEFT: f32 = 0.055;
const SEAMLESS_CROP_RIGHT: f32 = 0.945;

fn seamless_crops(total_pages: usize) -> DocCrops {
    DocCrops::uniform(
        total_pages,
        CropBox {
            left: SEAMLESS_CROP_LEFT,
            top: 0.0,
            right: SEAMLESS_CROP_RIGHT,
            bottom: 1.0,
        },
    )
}

fn collapse_selection_text(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Hash of the persistent text selection so cached GPU strips invalidate when it changes.
fn text_selection_sig(selection: Option<&TextSelection>) -> u64 {
    use std::hash::{Hash, Hasher};
    let Some(selection) = selection else {
        return 0;
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    selection.doc_gen.hash(&mut h);
    selection.page.hash(&mut h);
    selection.text.hash(&mut h);
    for rect in &selection.rects {
        (
            rect.x0.to_bits(),
            rect.y0.to_bits(),
            rect.x1.to_bits(),
            rect.y1.to_bits(),
        )
            .hash(&mut h);
    }
    h.finish()
}

fn effective_spread_for(spread: SpreadMode, mode: ViewMode, cols: u16) -> SpreadMode {
    if mode == ViewMode::Continuous && cols >= SPREAD_MIN_COLS {
        spread
    } else {
        SpreadMode::Single
    }
}

fn spread_gutter_for(metrics: TerminalMetrics, spread: SpreadMode) -> u32 {
    if spread == SpreadMode::Dual {
        (metrics.cell_w * 2).max(16)
    } else {
        0
    }
}

fn scroll_step(
    dy: i64,
    doc_y: &mut u64,
    layout: &StripLayout,
    view_h: u32,
    mode: ViewMode,
) -> ScrollOutcome {
    let max_y = layout.max_scroll_y(view_h);
    if mode == ViewMode::Continuous {
        let target = if dy >= 0 {
            doc_y.saturating_add(dy as u64)
        } else {
            doc_y.saturating_sub(dy.unsigned_abs())
        }
        .min(max_y);
        if target == *doc_y {
            ScrollOutcome::None
        } else {
            *doc_y = target;
            ScrollOutcome::Moved
        }
    } else if dy > 0 {
        if *doc_y < max_y {
            *doc_y = doc_y.saturating_add(dy as u64).min(max_y);
            ScrollOutcome::Moved
        } else {
            ScrollOutcome::PageNext
        }
    } else if dy < 0 {
        if *doc_y > 0 {
            *doc_y = doc_y.saturating_sub(dy.unsigned_abs());
            ScrollOutcome::Moved
        } else {
            ScrollOutcome::PagePrev
        }
    } else {
        ScrollOutcome::None
    }
}

#[allow(clippy::too_many_arguments)]
fn render_key(
    page: usize,
    view_w: u32,
    view_h: u32,
    fit: FitMode,
    zoom: f32,
    crop: CropBox,
    ink: InkMode,
    theme: Theme,
    doc_gen: u32,
) -> RenderKey {
    RenderKey {
        page,
        view_w,
        view_h,
        fit,
        zoom_milli: (zoom * 1000.0).round().max(0.0) as u32,
        crop,
        ink,
        bg: theme.bg,
        fg: theme.fg,
        doc_gen,
    }
}

#[allow(clippy::too_many_arguments)]
fn render_page_for_cache(
    doc: &PdfDocument<'_>,
    page: usize,
    view_w: u32,
    view_h: u32,
    crop: CropBox,
    fit: FitMode,
    zoom: f32,
    ink: InkMode,
    theme: Theme,
) -> Option<RenderedPage> {
    let mut rendered =
        render_page_fitted(doc, page as i32, view_w, view_h, crop, fit, zoom).ok()?;
    if ink == InkMode::Theme {
        recolor_page_rgba(
            &mut rendered.rgba,
            rendered.width,
            rendered.height,
            theme,
            &rendered.image_rects,
        );
    }
    Some(rendered)
}

fn push_input(text: &mut String, raw: &str, max: usize) {
    for ch in raw.chars() {
        if text.chars().count() >= max {
            break;
        }
        text.push(if ch.is_control() { ' ' } else { ch });
    }
}

fn filtered_outline<'a>(entries: &'a [OutlineEntry], filter: &str) -> Vec<&'a OutlineEntry> {
    let q = filter.trim().to_lowercase();
    if q.is_empty() {
        return entries.iter().collect();
    }
    entries
        .iter()
        .filter(|e| e.title.to_lowercase().contains(&q))
        .collect()
}

fn file_mtime(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn layer_lookup(
    layer: &str,
    human: &AnnotationStore,
    agents: &[(String, AnnotationStore)],
    id: u64,
) -> Option<Annotation> {
    if layer == HUMAN_LAYER {
        return human.get(id).cloned();
    }
    agents
        .iter()
        .find(|(slug, _)| slug == layer)
        .and_then(|(_, store)| store.get(id).cloned())
}

fn promote_agent(annot_dir: Option<&Path>, annot_key: &str, layer: &str, id: u64) -> Result<u64> {
    let Some(dir) = annot_dir else {
        bail!("annotations directory unavailable");
    };
    match annotations::promote_to_human(dir, annot_key, layer, id, now_ms())? {
        Some(new_id) => Ok(new_id),
        None => bail!("annotation disappeared from layer {layer}"),
    }
}

fn delete_in_layer(
    annot_dir: Option<&Path>,
    doc_key: &str,
    layer: &str,
    id: u64,
) -> Result<(Option<Annotation>, AnnotationStore)> {
    let Some(dir) = annot_dir else {
        bail!("annotations directory unavailable");
    };
    let (removed, committed) =
        annotations::transact_layer(dir, doc_key, layer, |live| Ok(live.remove(id)))?;
    Ok((removed, committed))
}

fn restore_in_layer(
    annot_dir: Option<&Path>,
    doc_key: &str,
    layer: &str,
    annot: Annotation,
) -> Result<AnnotationStore> {
    let Some(dir) = annot_dir else {
        bail!("annotations directory unavailable");
    };
    let ((), committed) = annotations::transact_layer(dir, doc_key, layer, |live| {
        live.restore(annot);
        Ok(())
    })?;
    Ok(committed)
}

fn recolor_in_layer(
    annot_dir: Option<&Path>,
    doc_key: &str,
    layer: &str,
    id: u64,
    color: HighlightColor,
) -> Result<AnnotationStore> {
    let Some(dir) = annot_dir else {
        bail!("annotations directory unavailable");
    };
    let (updated, committed) = annotations::transact_layer(dir, doc_key, layer, |live| {
        Ok(live.update_color(id, color, now_ms()))
    })?;
    if !updated {
        bail!("annotation not found in layer {layer}");
    }
    Ok(committed)
}

fn save_note_in_layer(
    annot_dir: Option<&Path>,
    doc_key: &str,
    id: u64,
    body: &str,
    template: Option<&Annotation>,
) -> Result<AnnotationStore> {
    let Some(dir) = annot_dir else {
        bail!("annotations directory unavailable");
    };
    let ((), committed) = annotations::transact_layer(dir, doc_key, HUMAN_LAYER, |live| {
        if live.update_note(id, body, now_ms()) {
            return Ok(());
        }
        let Some(template) = template else {
            bail!("annotation removed elsewhere");
        };
        live.add_styled(
            template.page,
            template.kind,
            template.style,
            template.highlight_color(),
            template.norm_rect().unwrap_or(NormRect {
                x0: 0.0,
                y0: 0.0,
                x1: 0.0,
                y1: 0.0,
            }),
            template.norm_rects(),
            &template.quote,
            body,
            HUMAN_LAYER,
            template.batch.as_deref(),
            now_ms(),
        );
        Ok(())
    })?;
    Ok(committed)
}

fn reload_local_layers(
    annot_dir: Option<&Path>,
    doc_key: &str,
    store: &mut AnnotationStore,
    agents: &mut Vec<(String, AnnotationStore)>,
) -> Vec<(String, u64, u64)> {
    let Some(dir) = annot_dir else {
        return Vec::new();
    };
    let (human, layers, _warnings) = annotations::load_all_layers(dir, doc_key);
    *store = human;
    *agents = layers;
    annotations::layer_mtime_fingerprint(dir, doc_key)
}

fn adopt_layer(
    store: &mut AnnotationStore,
    agents: &mut [(String, AnnotationStore)],
    layer: &str,
    committed: AnnotationStore,
) {
    if layer == HUMAN_LAYER {
        *store = committed;
    } else if let Some(slot) = agents.iter_mut().find(|(slug, _)| slug == layer) {
        slot.1 = committed;
    }
}

fn layer_fingerprint_entry(dir: &Path, doc_key: &str, layer: &str) -> Option<(u64, u64)> {
    let path = annotations::layer_store_path(dir, doc_key, layer).ok()?;
    let meta = fs::metadata(&path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    Some((mtime, meta.len()))
}

fn record_layer_fingerprint(
    fingerprint: &mut Vec<(String, u64, u64)>,
    layer: &str,
    entry: Option<(u64, u64)>,
) {
    fingerprint.retain(|(slug, _, _)| slug != layer);
    if let Some((mtime, len)) = entry {
        fingerprint.push((layer.to_string(), mtime, len));
    }
    fingerprint.sort();
}

fn drawer_entries(
    human: &AnnotationStore,
    agents: &[(String, AnnotationStore)],
    filter: &str,
    author_filter: AuthorFilter,
) -> Vec<(String, Annotation)> {
    let mut out = Vec::new();
    if author_filter.shows_human() {
        for annot in human.filtered(filter) {
            out.push((HUMAN_LAYER.to_string(), annot.clone()));
        }
    }
    if author_filter.shows_agent() {
        for (slug, store) in agents {
            for annot in store.filtered(filter) {
                out.push((slug.clone(), annot.clone()));
            }
        }
    }
    out.sort_by(|a, b| (a.1.page, a.1.created_ms, &a.0).cmp(&(b.1.page, b.1.created_ms, &b.0)));
    out
}

fn annotation_copy_text(annot: &Annotation) -> String {
    let note = annotations::clean_note(&annot.note);
    let quote = annotations::clean_quote(&annot.quote);
    match (note.trim().is_empty(), quote.trim().is_empty()) {
        (false, false) => format!("{note}\n\n{quote}"),
        (false, true) => note,
        (true, false) => quote,
        (true, true) => "(region)".to_string(),
    }
}

fn annot_overlays<'a>(
    page: usize,
    annots: impl Iterator<Item = &'a Annotation>,
    badge: u32,
    underline_px: u32,
    agent: bool,
) -> Vec<StyledOverlay> {
    let underline_px = underline_px.clamp(2, 4);
    let mut overlays = Vec::new();
    for annot in annots {
        let color = annot.highlight_color().rgb();
        let (fill_pct, underline, dashed) = match (annot.style, agent) {
            (AnnotStyle::Underline, false) => (0, underline_px, false),
            (AnnotStyle::Underline, true) => (0, underline_px, true),
            (AnnotStyle::Highlight, false) => (HUMAN_FILL_PCT, 0, false),
            (AnnotStyle::Highlight, true) => (AGENT_FILL_PCT, 0, false),
        };
        for rect in annot.norm_rects() {
            overlays.push(StyledOverlay {
                base: Overlay {
                    page,
                    rect,
                    color,
                    fill_pct,
                    border_px: 0,
                    badge_px: 0,
                },
                underline_px: underline,
                dashed,
                hollow_badge: false,
            });
        }
        let wants_badge = annot.kind == AnnotKind::Note || !annot.note.trim().is_empty();
        if wants_badge
            && badge > 0
            && let Some(anchor) = annot.norm_rect()
        {
            overlays.push(StyledOverlay {
                base: Overlay {
                    page,
                    rect: anchor,
                    color,
                    fill_pct: 0,
                    border_px: 0,
                    badge_px: badge,
                },
                underline_px: 0,
                dashed: false,
                hollow_badge: agent,
            });
        }
    }
    overlays
}

fn page_overlays(
    page: usize,
    human: &AnnotationStore,
    agents: &[(String, AnnotationStore)],
    badge: u32,
    underline_px: u32,
    agent_hidden: bool,
) -> Vec<StyledOverlay> {
    let mut overlays = annot_overlays(page, human.on_page(page as i32), badge, underline_px, false);
    if !agent_hidden {
        for (_, store) in agents {
            overlays.extend(annot_overlays(
                page,
                store.on_page(page as i32),
                badge,
                underline_px,
                true,
            ));
        }
    }
    overlays
}

fn key_is(key: &KeyEvent, code: KeyCode) -> bool {
    key.code == code
}

struct DocSession {
    source: ResolvedSource,
    abs_path: PathBuf,
    loaded: bool,
    start_paper: bool,
    total_pages: i32,
    dims: Vec<(f32, f32)>,
    crops: DocCrops,
    outline: Vec<OutlineEntry>,
    view_mode: ViewMode,
    fit_mode: FitMode,
    crop_enabled: bool,
    ink_mode: InkMode,
    zoom: f32,
    single_page: usize,
    spread: SpreadMode,
    doc_y: u64,
    scroll_x: u32,
    measured: Vec<Option<(u32, u32)>>,
    doc_gen: u32,
    jump_stack: Vec<ScrollAnchor>,
    search_query: String,
    search_hits: Vec<SearchHit>,
    active_hit: usize,
    watch: bool,
    last_mtime: Option<SystemTime>,
    unseen_by: Option<String>,
    human_store: AnnotationStore,
    agent_stores: Vec<(String, AnnotationStore)>,
    layer_fp: Vec<(String, u64, u64)>,
    last_view: (u32, u32, u16, u16),
    seamless: bool,
}

impl DocSession {
    #[allow(clippy::too_many_arguments)]
    fn placeholder(
        mut source: ResolvedSource,
        start_paper: bool,
        watch: bool,
        doc_gen: u32,
        view_w: u32,
        view_h: u32,
        metrics: TerminalMetrics,
    ) -> Self {
        let abs_path = source.pdf_path.clone();
        let seamless = crate::web_article::is_seamless_pdf(&source.pdf_path);
        if looks_like_code_title(&source.display_title)
            && let Some(human_title) = cached_doc_title(&abs_path)
        {
            source.display_title = human_title;
        }
        let title = term_text::sanitize(&source.display_title, 120);
        Self {
            source,
            abs_path,
            loaded: false,
            start_paper,
            total_pages: 0,
            dims: Vec::new(),
            crops: DocCrops::uniform(1, CropBox::full()),
            outline: Vec::new(),
            view_mode: ViewMode::Continuous,
            fit_mode: FitMode::Width,
            crop_enabled: true,
            ink_mode: if start_paper {
                InkMode::Paper
            } else {
                InkMode::Theme
            },
            zoom: 1.0,
            single_page: 0,
            spread: SpreadMode::Single,
            doc_y: 0,
            scroll_x: 0,
            measured: Vec::new(),
            doc_gen,
            jump_stack: Vec::new(),
            search_query: String::new(),
            search_hits: Vec::new(),
            active_hit: 0,
            watch,
            last_mtime: None,
            unseen_by: None,
            human_store: AnnotationStore::new(&title, 0),
            agent_stores: Vec::new(),
            layer_fp: Vec::new(),
            last_view: (view_w, view_h, metrics.cols, metrics.rows.saturating_sub(1)),
            seamless,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn ensure_loaded<'a>(
        &mut self,
        engine: &'a PdfEngine,
        password: Option<&str>,
        annot_dir: Option<&Path>,
        view_w: u32,
        view_h: u32,
        metrics: TerminalMetrics,
    ) -> Result<(Option<pdfium_render::prelude::PdfDocument<'a>>, Vec<String>)> {
        if self.loaded {
            return Ok((None, Vec::new()));
        }
        let pdf = engine.open(&self.abs_path, password)?;
        let total_pages = pdf.pages().len();
        if total_pages == 0 {
            bail!("PDF has 0 pages");
        }
        let dims = page_dimensions_pt(&pdf);
        let (crops, outline, extracted_title) =
            load_or_compute_doc_meta_with_title(&self.abs_path, &pdf);
        if let Some(human_title) = extracted_title
            && looks_like_code_title(&self.source.display_title)
        {
            self.source.display_title = human_title;
        }
        let title = term_text::sanitize(&self.source.display_title, 120);
        let saved = state_dir()
            .ok()
            .and_then(|dir| load_state(&dir, &self.source.state_key))
            .unwrap_or_default();
        let (mut human_store, agent_stores, warnings) = match annot_dir {
            Some(dir) => annotations::load_all_layers(dir, &self.source.state_key),
            None => (
                AnnotationStore::new(&title, total_pages),
                Vec::new(),
                Vec::new(),
            ),
        };
        human_store.title = title;
        human_store.page_count = total_pages;
        let layer_fp = annot_dir
            .map(|dir| annotations::layer_mtime_fingerprint(dir, &self.source.state_key))
            .unwrap_or_default();
        let last_mtime = if self.watch {
            self.source.watch_path.as_deref().and_then(file_mtime)
        } else {
            None
        };
        self.total_pages = total_pages;
        self.dims = dims;
        self.crops = if self.seamless {
            seamless_crops(total_pages as usize)
        } else {
            crops
        };
        self.outline = outline;
        self.view_mode = saved.view_mode;
        self.fit_mode = saved.fit_mode;
        self.crop_enabled = saved.crop_enabled;
        self.ink_mode = if self.start_paper {
            InkMode::Paper
        } else {
            saved.ink_mode
        };
        self.zoom = saved.zoom.clamp(0.4, 3.0);
        self.single_page = saved.page_index.clamp(0, total_pages - 1) as usize;
        self.spread = if saved.spread_dual {
            SpreadMode::Dual
        } else {
            SpreadMode::Single
        };
        self.doc_y = 0;
        self.scroll_x = 0;
        self.measured = vec![None; total_pages as usize];
        self.last_mtime = last_mtime;
        self.human_store = human_store;
        self.agent_stores = agent_stores;
        self.layer_fp = layer_fp;
        self.last_view = (view_w, view_h, metrics.cols, metrics.rows.saturating_sub(1));
        self.loaded = true;
        self.restore_scroll(&saved, view_w, view_h, metrics);
        Ok((Some(pdf), warnings))
    }

    #[allow(clippy::too_many_arguments)]
    fn open(
        engine: &PdfEngine,
        source: ResolvedSource,
        password: Option<&str>,
        start_paper: bool,
        watch: bool,
        doc_gen: u32,
        annot_dir: Option<&Path>,
        view_w: u32,
        view_h: u32,
        metrics: TerminalMetrics,
    ) -> Result<(Self, Vec<String>)> {
        let mut session =
            Self::placeholder(source, start_paper, watch, doc_gen, view_w, view_h, metrics);
        let (_pdf, warnings) =
            session.ensure_loaded(engine, password, annot_dir, view_w, view_h, metrics)?;
        Ok((session, warnings))
    }

    fn title(&self) -> String {
        term_text::sanitize(&self.source.display_title, 120)
    }

    fn target(&self) -> String {
        stack_target(&self.source)
    }

    fn layout(&self, view_w: u32, view_h: u32, metrics: TerminalMetrics) -> StripLayout {
        let spread = if self.seamless {
            SpreadMode::Single
        } else {
            effective_spread_for(self.spread, self.view_mode, metrics.cols)
        };
        let gap = gap_for_session(metrics, self.view_mode, self.seamless);
        if spread == SpreadMode::Dual {
            return StripLayout::build_spread(
                &self.dims,
                &self.crops,
                self.crop_enabled,
                &self.measured,
                view_w,
                view_h,
                self.fit_mode,
                self.zoom,
                gap,
                self.view_mode,
                self.single_page,
                spread,
                spread_gutter_for(metrics, spread),
            );
        }
        StripLayout::build(
            &self.dims,
            &self.crops,
            self.crop_enabled,
            &self.measured,
            view_w,
            view_h,
            self.fit_mode,
            self.zoom,
            gap,
            self.view_mode,
            self.single_page,
        )
    }

    fn crop_for(&self, page: usize) -> CropBox {
        if self.crop_enabled {
            self.crops.for_page(page as i32)
        } else {
            CropBox::full()
        }
    }

    fn restore_scroll(
        &mut self,
        saved: &DocState,
        view_w: u32,
        view_h: u32,
        metrics: TerminalMetrics,
    ) {
        let layout = self.layout(view_w, view_h, metrics);
        let page = self.single_page;
        let frac = match saved.page_frac {
            Some(frac) => frac.clamp(0.0, 0.9999),
            None => {
                let slot_h = layout
                    .slot_for_page(page)
                    .and_then(|si| layout.slots.get(si))
                    .map(|slot| slot.h)
                    .unwrap_or(1)
                    .max(1);
                (saved.scroll_y as f32 / slot_h as f32).clamp(0.0, 0.9999)
            }
        };
        self.doc_y = layout
            .doc_y_for_top(ScrollAnchor { page, frac })
            .min(layout.max_scroll_y(view_h));
        self.scroll_x = 0;
        self.last_view = (view_w, view_h, metrics.cols, metrics.rows.saturating_sub(1));
    }

    fn doc_state(&self, layout: &StripLayout) -> DocState {
        let anchor = layout.top_anchor(self.doc_y);
        let slot_h = layout
            .slot_for_page(anchor.page)
            .and_then(|si| layout.slots.get(si))
            .map(|slot| slot.h)
            .unwrap_or(1)
            .max(1);
        DocState {
            page_index: anchor.page as i32,
            page_frac: Some(anchor.frac),
            scroll_y: (anchor.frac * slot_h as f32).round() as u32,
            zoom: self.zoom,
            fit_mode: self.fit_mode,
            crop_enabled: self.crop_enabled,
            ink_mode: self.ink_mode,
            view_mode: self.view_mode,
            spread_dual: self.spread == SpreadMode::Dual,
        }
    }

    fn reload_layers_from_disk(&mut self, dir: &Path) {
        let (human, agents, _warnings) = annotations::load_all_layers(dir, &self.source.state_key);
        self.human_store = human;
        self.human_store.title = self.title();
        self.human_store.page_count = self.total_pages;
        self.agent_stores = agents;
        self.layer_fp = annotations::layer_mtime_fingerprint(dir, &self.source.state_key);
    }

    fn note_count(&self) -> usize {
        self.human_store.items.len()
            + self
                .agent_stores
                .iter()
                .map(|(_, store)| store.items.len())
                .sum::<usize>()
    }
}

fn env_block(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn stack_entry_for(session: &DocSession) -> StackEntry {
    StackEntry {
        target: session.target(),
        display_title: session.title(),
        page_1: session.single_page as i32 + 1,
        total_pages: session.total_pages,
        last_opened_ms: now_ms(),
    }
}

fn persist_stack(
    dir: &Path,
    stack_key: &str,
    stack_name: &str,
    sessions: &[DocSession],
    active_idx: usize,
) {
    let mut store = shelf::load_stack(dir, stack_key);
    store.name = stack_name.to_string();
    store.open_targets = sessions.iter().map(|session| session.target()).collect();
    store.active_index = active_idx.min(sessions.len().saturating_sub(1));
    let _ = shelf::save_stack(dir, stack_key, &store);
}

fn session_page_1(session: &DocSession, view_w: u32, view_h: u32, metrics: TerminalMetrics) -> i32 {
    let layout = session.layout(view_w, view_h, metrics);
    layout.center_page(session.doc_y, view_h) as i32 + 1
}

fn session_json(
    session: &DocSession,
    view_w: u32,
    view_h: u32,
    metrics: TerminalMetrics,
) -> serde_json::Value {
    serde_json::json!({
        "state_key": session.source.state_key,
        "display_title": session.title(),
        "pdf_path": session.abs_path.to_string_lossy(),
        "page_1": session_page_1(session, view_w, view_h, metrics),
        "total_pages": session.total_pages,
        "notes": session.note_count(),
        "unseen": session.unseen_by,
    })
}

fn status_json(
    sessions: &[DocSession],
    active_idx: usize,
    stack_name: &str,
    view_w: u32,
    view_h: u32,
    metrics: TerminalMetrics,
) -> serde_json::Value {
    let active = &sessions[active_idx];
    serde_json::json!({
        "active_index": active_idx + 1,
        "state_key": active.source.state_key,
        "display_title": active.title(),
        "pdf_path": active.abs_path.to_string_lossy(),
        "page_1": session_page_1(active, view_w, view_h, metrics),
        "total_pages": active.total_pages,
        "stack_name": stack_name,
        "active": session_json(active, view_w, view_h, metrics),
        "docs": sessions
            .iter()
            .map(|session| session_json(session, view_w, view_h, metrics))
            .collect::<Vec<_>>(),
    })
}

fn find_session(sessions: &[DocSession], query: &str) -> Option<usize> {
    let query = query.trim();
    if query.is_empty() {
        return None;
    }
    if let Ok(index) = query.parse::<usize>()
        && index >= 1
        && index <= sessions.len()
    {
        return Some(index - 1);
    }
    if let Some(index) = sessions
        .iter()
        .position(|session| session.source.state_key == query)
    {
        return Some(index);
    }
    if let Some(index) = sessions
        .iter()
        .position(|session| session.target() == query)
    {
        return Some(index);
    }
    let lower = query.to_lowercase();
    sessions
        .iter()
        .position(|session| session.title().to_lowercase().contains(&lower))
}

fn jump_to(
    session: &mut DocSession,
    page: usize,
    norm_y: f32,
    metrics: TerminalMetrics,
    view_w: u32,
    view_h: u32,
) {
    let page = page.min(session.total_pages.saturating_sub(1) as usize);
    let layout = session.layout(view_w, view_h, metrics);
    session.jump_stack.push(layout.top_anchor(session.doc_y));
    if session.view_mode == ViewMode::Single {
        session.single_page = page;
    }
    let layout = session.layout(view_w, view_h, metrics);
    let slot = layout
        .slot_for_page(page)
        .and_then(|si| layout.slots.get(si))
        .copied();
    let crop = session.crop_for(page);
    let cropped_y = slot
        .map(|slot| {
            let frac = ((norm_y - crop.top) / crop.height_frac()).clamp(0.0, 1.0);
            (frac * slot.h.max(1) as f32).round() as u64
        })
        .unwrap_or(0);
    let base = layout.page_top(page);
    session.doc_y = base
        .saturating_add(cropped_y)
        .saturating_sub(view_h as u64 / 3)
        .min(layout.max_scroll_y(view_h));
    session.scroll_x = 0;
}

enum RailClick {
    Doc(usize),
    Outline(usize),
}

fn rail_click_target(
    sessions: &[DocSession],
    active_idx: usize,
    clicked_row: usize,
    metrics: TerminalMetrics,
    center_page: usize,
) -> Option<RailClick> {
    let canvas_rows = metrics.rows.saturating_sub(1) as usize;
    if clicked_row == 0 || clicked_row >= canvas_rows || sessions.is_empty() {
        return None;
    }
    let docs_len = sessions.len();
    let body_rows = canvas_rows.saturating_sub(1);
    let docs_cap = ((body_rows * 55) / 100).max(1).min(body_rows).min(docs_len);
    let doc_start = if docs_len > docs_cap {
        active_idx
            .saturating_sub(docs_cap / 2)
            .min(docs_len - docs_cap)
    } else {
        0
    };
    if (1..=docs_cap).contains(&clicked_row) {
        let index = doc_start + (clicked_row - 1);
        return (index < docs_len).then_some(RailClick::Doc(index));
    }
    let outline_header = docs_cap + 1;
    if clicked_row <= outline_header {
        return None;
    }
    let outline_rows = canvas_rows.saturating_sub(outline_header + 1);
    if outline_rows == 0 {
        return None;
    }
    let entries = filtered_outline(&sessions[active_idx].outline, "");
    if entries.is_empty() {
        return None;
    }
    let active_pos = entries
        .iter()
        .rposition(|entry| entry.page_index.max(0) as usize <= center_page)
        .unwrap_or(0);
    let start = if entries.len() > outline_rows {
        active_pos
            .saturating_sub(outline_rows / 2)
            .min(entries.len() - outline_rows)
    } else {
        0
    };
    let offset = clicked_row - (outline_header + 1);
    entries
        .get(start + offset)
        .map(|entry| RailClick::Outline(entry.page_index.max(0) as usize))
}

fn stack_target(source: &ResolvedSource) -> String {
    match source.state_key.strip_prefix("url:") {
        Some(url) => url.to_string(),
        None => source.state_key.clone(),
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_ctl_request(
    ctx: &CtlCtx<'_>,
    request: CtlRequest,
    sessions: &mut Vec<DocSession>,
    active_idx: &mut usize,
    next_doc_gen: &mut u32,
    toast: &mut Option<(String, Instant)>,
    note_editor_active: bool,
    fetch_worker: &mut FetchWorker,
    resolver: &Resolver,
    origin: Option<GlobalJump>,
    global_history: &mut GlobalHistory,
) -> CtlResponse {
    match request {
        CtlRequest::Ping => CtlResponse::ok(serde_json::json!({"pong": true})),
        CtlRequest::Status => CtlResponse::ok(status_json(
            sessions,
            *active_idx,
            ctx.stack_name,
            ctx.view_w,
            ctx.view_h,
            ctx.metrics,
        )),
        CtlRequest::Open {
            target,
            focus,
            page,
            find,
            by,
        } => {
            if focus && note_editor_active {
                return CtlResponse::err(NOTE_EDITOR_BUSY);
            }
            let identity = target_identity(&target);
            let already_open = find_session_by_identity(sessions, &identity);
            let (index, new_session) = match already_open {
                Some(index) => {
                    if !sessions[index].loaded {
                        let _ = sessions[index].ensure_loaded(
                            ctx.engine,
                            ctx.password.as_deref(),
                            ctx.annot_dir,
                            ctx.view_w,
                            ctx.view_h,
                            ctx.metrics,
                        );
                    }
                    (index, None)
                }
                None if is_instant_target(&target) => {
                    let resolved = match resolve_source(&target) {
                        Ok(source) => source,
                        Err(err) => return CtlResponse::err(format!("{err:#}")),
                    };
                    match sessions
                        .iter()
                        .position(|session| session.source.state_key == resolved.state_key)
                    {
                        Some(index) => (index, None),
                        None => match open_session(ctx, next_doc_gen, resolved) {
                            Ok(session) => (sessions.len(), Some(session)),
                            Err(err) => return CtlResponse::err(format!("{err:#}")),
                        },
                    }
                }
                None => {
                    let intent = if focus {
                        OpenIntent::Foreground
                    } else {
                        OpenIntent::Background
                    };
                    let extras = OpenExtras {
                        page,
                        find,
                        by: by.clone(),
                    };
                    return match fetch_worker.submit(
                        &target,
                        &identity,
                        intent,
                        origin,
                        extras,
                        resolver.clone(),
                    ) {
                        SubmitOutcome::Queued(_) | SubmitOutcome::AlreadyInFlight(_) => {
                            CtlResponse::ok(serde_json::json!({
                                "queued": true,
                                "target": target,
                                "focused": false,
                            }))
                        }
                        SubmitOutcome::Busy => CtlResponse::err("fetch queue full"),
                    };
                }
            };
            if let Some(requested) = page {
                let total = match &new_session {
                    Some(session) => session.total_pages,
                    None => sessions[index].total_pages,
                };
                if requested < 1 || requested > total {
                    return CtlResponse::err(format!("page {requested} out of range 1..={total}"));
                }
            }
            let index = match new_session {
                Some(session) => {
                    sessions.push(session);
                    sessions.len() - 1
                }
                None => index,
            };
            if let Some(page) = page {
                jump_to(
                    &mut sessions[index],
                    (page - 1) as usize,
                    0.0,
                    ctx.metrics,
                    ctx.view_w,
                    ctx.view_h,
                );
            }
            if let Some(phrase) = find
                .as_deref()
                .map(str::trim)
                .filter(|phrase| !phrase.is_empty())
            {
                run_find(ctx, &mut sessions[index], phrase);
            }
            if focus {
                *active_idx = index;
                sessions[index].unseen_by = None;
                *toast = Some((
                    format!("opened {}", sessions[index].title()),
                    Instant::now() + Duration::from_secs(2),
                ));
            } else {
                sessions[index].unseen_by = by
                    .filter(|value| !value.trim().is_empty())
                    .or_else(|| Some("agent".to_string()));
                *toast = Some((
                    format!("+ {} · b to open", sessions[index].title()),
                    Instant::now() + Duration::from_secs(3),
                ));
            }
            CtlResponse::ok(serde_json::json!({
                "index": index + 1,
                "state_key": sessions[index].source.state_key,
                "display_title": sessions[index].title(),
                "focused": focus,
            }))
        }
        CtlRequest::Switch { query } => {
            if note_editor_active {
                return CtlResponse::err(NOTE_EDITOR_BUSY);
            }
            match find_session(sessions, &query) {
                Some(index) => {
                    if let Err(err) = sessions[index].ensure_loaded(
                        ctx.engine,
                        ctx.password.as_deref(),
                        ctx.annot_dir,
                        ctx.view_w,
                        ctx.view_h,
                        ctx.metrics,
                    ) {
                        return CtlResponse::err(format!("open failed: {err:#}"));
                    }
                    *active_idx = index;
                    sessions[index].unseen_by = None;
                    CtlResponse::ok(serde_json::json!({
                        "index": index + 1,
                        "state_key": sessions[index].source.state_key,
                        "display_title": sessions[index].title(),
                    }))
                }
                None => CtlResponse::err(format!("no open document matches '{query}'")),
            }
        }
        CtlRequest::Close { query } => {
            if note_editor_active {
                return CtlResponse::err(NOTE_EDITOR_BUSY);
            }
            let target = match query.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
                Some(query) => find_session(sessions, query),
                None => Some(*active_idx),
            };
            match target {
                Some(index) if sessions.len() > 1 => {
                    let removed_key = sessions[index].source.state_key.clone();
                    close_session(ctx, sessions, active_idx, index);
                    global_history
                        .prune_closed(&removed_key, &links::session_identity(&removed_key));
                    CtlResponse::ok(serde_json::json!({
                        "closed": index + 1,
                        "docs": sessions.len(),
                    }))
                }
                Some(_) => CtlResponse::err("refusing to close the last open document"),
                None => CtlResponse::err("no open document matched"),
            }
        }
        CtlRequest::Goto { page, y, doc } => {
            let target = match doc.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
                Some(query) => match find_session(sessions, query) {
                    Some(index) => index,
                    None => {
                        return CtlResponse::err(format!("no open document matches '{query}'"));
                    }
                },
                None => *active_idx,
            };
            if target != *active_idx && note_editor_active {
                return CtlResponse::err(NOTE_EDITOR_BUSY);
            }
            if let Err(err) = sessions[target].ensure_loaded(
                ctx.engine,
                ctx.password.as_deref(),
                ctx.annot_dir,
                ctx.view_w,
                ctx.view_h,
                ctx.metrics,
            ) {
                return CtlResponse::err(format!("open failed: {err:#}"));
            }
            let total = sessions[target].total_pages;
            if page < 1 || page > total {
                return CtlResponse::err(format!("page {page} out of range 1..={total}"));
            }
            *active_idx = target;
            jump_to(
                &mut sessions[target],
                (page - 1) as usize,
                y.unwrap_or(0.0).clamp(0.0, 1.0),
                ctx.metrics,
                ctx.view_w,
                ctx.view_h,
            );
            CtlResponse::ok(serde_json::json!({
                "page_1": page,
                "index": target + 1,
            }))
        }
        CtlRequest::Peek { mode, out: _ } => peek(ctx, sessions, *active_idx, &mode),
        CtlRequest::ReloadAnnotations { doc_key, by } => {
            let mut updated = 0usize;
            if let Some(dir) = ctx.annot_dir {
                for (index, session) in sessions.iter_mut().enumerate() {
                    if let Some(key) = doc_key.as_deref()
                        && session.source.state_key != key
                    {
                        continue;
                    }
                    session.reload_layers_from_disk(dir);
                    updated += 1;
                    if index == *active_idx {
                        let who = by.as_deref().unwrap_or("agent");
                        *toast = Some((
                            format!("{who} updated annotations"),
                            Instant::now() + Duration::from_secs(3),
                        ));
                    }
                }
            }
            CtlResponse::ok(serde_json::json!({"updated": updated}))
        }
        CtlRequest::Search { query, limit } => {
            let q = query.trim();
            if q.is_empty() {
                return CtlResponse::err("search query is empty");
            }
            if q.chars().count() > 200 {
                return CtlResponse::err("search query is too long (max 200 chars)");
            }
            let max_hits = limit.unwrap_or(50).clamp(1, 200);
            let per_doc = max_hits.min(50);
            let res = stack_search(
                ctx.engine,
                ctx.password.as_deref(),
                sessions,
                *active_idx,
                q,
                max_hits,
                per_doc,
                Instant::now() + Duration::from_millis(1_500),
            );
            let hits: Vec<serde_json::Value> = res
                .hits
                .iter()
                .map(|hit| {
                    serde_json::json!({
                        "index": hit.doc + 1,
                        "state_key": hit.state_key,
                        "display_title": hit.title,
                        "page_1": hit.page + 1,
                        "y": hit.norm_y,
                        "snippet": hit.snippet,
                    })
                })
                .collect();
            let mut payload = serde_json::json!({
                "query": q,
                "hits": hits,
                "truncated": res.truncated,
                "searched_docs": res.searched,
                "skipped_docs": res.skipped,
            });
            trim_search_json(&mut payload, 60_000);
            CtlResponse::ok(payload)
        }
    }
}

fn run_find(ctx: &CtlCtx<'_>, session: &mut DocSession, phrase: &str) {
    let Ok(pdf) = ctx.engine.open(&session.abs_path, ctx.password.as_deref()) else {
        return;
    };
    session.search_query = phrase.to_string();
    session.search_hits = search_document(&pdf, phrase);
    session.active_hit = 0;
    if let Some(hit) = session.search_hits.first().cloned() {
        let page = hit.page_index.max(0) as usize;
        jump_to(
            session,
            page,
            hit.norm_y0,
            ctx.metrics,
            ctx.view_w,
            ctx.view_h,
        );
    }
}

fn peek(ctx: &CtlCtx<'_>, sessions: &[DocSession], active_idx: usize, mode: &str) -> CtlResponse {
    let session = &sessions[active_idx];
    match mode {
        "text" => {
            let layout = session.layout(ctx.view_w, ctx.view_h, ctx.metrics);
            let page = layout
                .center_page(session.doc_y, ctx.view_h)
                .min(session.total_pages.saturating_sub(1) as usize);
            match ctx.engine.open(&session.abs_path, ctx.password.as_deref()) {
                Ok(pdf) => match crate::doc::extract_page_text(&pdf, page as i32) {
                    Ok(text) => CtlResponse::ok(serde_json::json!({
                        "page_1": page as i32 + 1,
                        "text": text,
                    })),
                    Err(err) => CtlResponse::err(format!("{err:#}")),
                },
                Err(err) => CtlResponse::err(format!("{err:#}")),
            }
        }
        "png" => match peek_bundle(ctx, session) {
            Ok(path) => CtlResponse::ok(serde_json::json!({"path": path})),
            Err(err) => CtlResponse::err(format!("{err:#}")),
        },
        other => CtlResponse::err(format!("unknown peek mode '{other}'")),
    }
}

fn peek_bundle(ctx: &CtlCtx<'_>, session: &DocSession) -> Result<String> {
    let pdf = ctx
        .engine
        .open(&session.abs_path, ctx.password.as_deref())?;
    let layout = session.layout(ctx.view_w, ctx.view_h, ctx.metrics);
    let page = layout
        .center_page(session.doc_y, ctx.view_h)
        .min(session.total_pages.saturating_sub(1) as usize);
    let slot = layout
        .slot_for_page(page)
        .and_then(|si| layout.slots.get(si))
        .copied()
        .ok_or_else(|| anyhow!("page {} is not in the strip", page + 1))?;
    let crop = session.crop_for(page);
    let rect = layout
        .visible_page_rect(
            page,
            session.doc_y,
            session.scroll_x,
            ctx.view_w,
            ctx.view_h,
        )
        .unwrap_or(PixelRect {
            x: 0,
            y: 0,
            w: slot.w,
            h: slot.h,
        });
    let img = render_region_paper_2x(&pdf, page as i32, crop, slot.w, slot.h, rect)?;
    let text = extract_text_in_cropped_rect(&pdf, page as i32, crop, slot.w, slot.h, rect)
        .unwrap_or_default();
    let root = handoff_root_dir()?;
    let bundle =
        write_handoff_bundle(&root, &session.abs_path, page as i32 + 1, rect, &img, &text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&bundle.png_path, fs::Permissions::from_mode(0o600));
        let _ = fs::set_permissions(&bundle.dir, fs::Permissions::from_mode(0o700));
    }
    Ok(bundle.png_path.display().to_string())
}

fn open_session(
    ctx: &CtlCtx<'_>,
    next_doc_gen: &mut u32,
    source: ResolvedSource,
) -> Result<DocSession> {
    let (session, _warnings) = DocSession::open(
        ctx.engine,
        source,
        ctx.password.as_deref(),
        false,
        false,
        *next_doc_gen,
        ctx.annot_dir,
        ctx.view_w,
        ctx.view_h,
        ctx.metrics,
    )?;
    *next_doc_gen = next_doc_gen.wrapping_add(1).max(1);
    Ok(session)
}

fn add_session(
    ctx: &CtlCtx<'_>,
    sessions: &mut Vec<DocSession>,
    next_doc_gen: &mut u32,
    source: ResolvedSource,
) -> Result<usize> {
    let session = open_session(ctx, next_doc_gen, source)?;
    sessions.push(session);
    Ok(sessions.len() - 1)
}

fn close_session(
    ctx: &CtlCtx<'_>,
    sessions: &mut Vec<DocSession>,
    active_idx: &mut usize,
    index: usize,
) {
    let session = sessions.remove(index);
    if session.loaded {
        let layout = session.layout(ctx.view_w, ctx.view_h, ctx.metrics);
        if let Ok(dir) = state_dir() {
            let _ = save_state(&dir, &session.source.state_key, session.doc_state(&layout));
        }
        let _ = shelf::record_recent(ctx.shelf_dir, stack_entry_for(&session));
    }
    if *active_idx >= sessions.len() {
        *active_idx = sessions.len().saturating_sub(1);
    } else if index < *active_idx {
        *active_idx -= 1;
    }
}

const LINK_CACHE_MAX: usize = 64;

fn cached_page_links<'a>(
    cache: &'a mut HashMap<(u32, usize), Vec<PageLink>>,
    doc_gen: u32,
    doc: &PdfDocument<'_>,
    page: usize,
) -> &'a [PageLink] {
    if cache.len() >= LINK_CACHE_MAX && !cache.contains_key(&(doc_gen, page)) {
        cache.clear();
    }
    cache.entry((doc_gen, page)).or_insert_with(|| {
        let mut links = extract_page_links(doc, page as i32);
        let mentions = extract_page_arxiv_mentions(doc, page as i32, &links);
        links.extend(mentions);
        links
    })
}

fn link_rect_in_crop(
    rect: NormRect,
    crop: CropBox,
    slot_w: u32,
    slot_h: u32,
) -> Option<(i64, i64, i64, i64)> {
    if rect.x1 <= crop.left
        || rect.x0 >= crop.right
        || rect.y1 <= crop.top
        || rect.y0 >= crop.bottom
    {
        return None;
    }
    let (x0, y0, x1, y1) = rect.to_cropped_px(crop, slot_w, slot_h);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some((x0, y0, x1, y1))
}

#[allow(clippy::too_many_arguments)]
fn link_at_cropped_pixel(
    cache: &mut HashMap<(u32, usize), Vec<PageLink>>,
    doc_gen: u32,
    doc: &PdfDocument<'_>,
    page: usize,
    crop: CropBox,
    slot_w: u32,
    slot_h: u32,
    px: u32,
    py: u32,
) -> Option<(LinkClass, LinkAction)> {
    let px = px as i64;
    let py = py as i64;
    for link in cached_page_links(cache, doc_gen, doc, page) {
        let Some((x0, y0, x1, y1)) = link_rect_in_crop(link.rect, crop, slot_w, slot_h) else {
            continue;
        };
        if px < x0 || px >= x1 || py < y0 || py >= y1 {
            continue;
        }
        if let Some(classified) = links::classify(&link.target, link.dest_y) {
            return Some(classified);
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn visible_link_hints(
    layout: &StripLayout,
    doc: &PdfDocument<'_>,
    doc_gen: u32,
    cache: &mut HashMap<(u32, usize), Vec<PageLink>>,
    crop_for: &dyn Fn(usize) -> CropBox,
    doc_y: u64,
    scroll_x: u32,
    view_w: u32,
    view_h: u32,
) -> Vec<VisibleHint> {
    let mut found: Vec<(i64, i64, VisibleHint)> = Vec::new();
    let y_off = layout.y_offset(view_h) as i64;
    for slot_idx in layout.visible(doc_y, view_h) {
        let Some(slot) = layout.slots.get(slot_idx).copied() else {
            continue;
        };
        let crop = crop_for(slot.page);
        let slot_x = layout.strip_x(slot_idx) as i64 - scroll_x as i64;
        let slot_y = slot.y as i64 - doc_y as i64 + y_off;
        for link in cached_page_links(cache, doc_gen, doc, slot.page) {
            let Some((class, action)) = links::classify(&link.target, link.dest_y) else {
                continue;
            };
            let Some((x0, y0, x1, y1)) = link_rect_in_crop(link.rect, crop, slot.w, slot.h) else {
                continue;
            };
            let left = (slot_x + x0).max(0);
            let top = (slot_y + y0).max(0);
            let right = (slot_x + x1).min(view_w as i64);
            let bottom = (slot_y + y1).min(view_h as i64);
            if right <= left || bottom <= top {
                continue;
            }
            found.push((
                top,
                left,
                VisibleHint {
                    label: String::new(),
                    page: slot.page,
                    rect: link.rect,
                    class,
                    action,
                },
            ));
        }
    }
    found.sort_by_key(|(screen_y, screen_x, _)| (*screen_y, *screen_x));
    found.truncate(hints::MAX_HINTS);
    let labels = hints::hint_labels(found.len());
    found
        .into_iter()
        .zip(labels)
        .map(|((_, _, mut hint), label)| {
            hint.label = label;
            hint
        })
        .collect()
}

fn crop_frac_to_full_norm_y(frac: f32, crop: &CropBox) -> f32 {
    (crop.top + frac.clamp(0.0, 1.0) * crop.height_frac()).clamp(0.0, 1.0)
}

fn full_norm_y_to_crop_frac(norm_y: f32, crop: &CropBox) -> f32 {
    let height = crop.height_frac();
    if height <= 0.0 {
        return 0.0;
    }
    ((norm_y - crop.top) / height).clamp(0.0, 1.0)
}

fn current_origin(state_key: &str, layout: &StripLayout, doc_y: u64, crop: CropBox) -> GlobalJump {
    let anchor = layout.top_anchor(doc_y);
    GlobalJump {
        state_key: state_key.to_string(),
        page: anchor.page,
        norm_y: crop_frac_to_full_norm_y(anchor.frac, &crop),
    }
}

fn session_origin(
    session: &DocSession,
    view_w: u32,
    view_h: u32,
    metrics: TerminalMetrics,
) -> GlobalJump {
    let layout = session.layout(view_w, view_h, metrics);
    let anchor = layout.top_anchor(session.doc_y);
    current_origin(
        &session.source.state_key,
        &layout,
        session.doc_y,
        session.crop_for(anchor.page),
    )
}

fn set_session_anchor(
    session: &mut DocSession,
    page: usize,
    norm_y: f32,
    view_w: u32,
    view_h: u32,
    metrics: TerminalMetrics,
) {
    if session.total_pages <= 0 {
        return;
    }
    let page = page.min(session.total_pages.saturating_sub(1) as usize);
    if session.view_mode == ViewMode::Single {
        session.single_page = page;
    }
    let layout = session.layout(view_w, view_h, metrics);
    let crop = session.crop_for(page);
    let frac = full_norm_y_to_crop_frac(norm_y, &crop).min(0.9999);
    session.doc_y = layout
        .doc_y_for_top(ScrollAnchor { page, frac })
        .min(layout.max_scroll_y(view_h));
    session.scroll_x = 0;
}

fn target_identity(target: &str) -> String {
    links::predicted_identity(target).unwrap_or_else(|| canonical_doc_identity(target))
}

fn find_session_by_identity(sessions: &[DocSession], identity: &str) -> Option<usize> {
    sessions.iter().position(|session| {
        links::session_identity(&session.source.state_key) == identity
            || session.source.state_key == identity
    })
}

fn cached_pdf_ready(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 1024];
    let read = file.read(&mut head).unwrap_or(0);
    crate::source::check_pdf_magic(&head[..read]).is_ok()
}

fn is_instant_target(target: &str) -> bool {
    let path = Path::new(target.trim());
    if path.is_file() {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext.eq_ignore_ascii_case("pdf") {
            return true;
        }
    }
    if let Some(id) = crate::source::extract_arxiv_id(target) {
        return crate::source::arxiv_cache_dir()
            .map(|dir| cached_pdf_ready(&dir.join(format!("{id}.pdf"))))
            .unwrap_or(false);
    }
    if crate::source::is_remote_url(target) {
        return crate::source::url_cache_dir()
            .map(|dir| dir.join(format!("{}.pdf", crate::source::url_cache_key(target))))
            .map(|dest| cached_pdf_ready(&dest))
            .unwrap_or(false);
    }
    false
}

fn back_step(identity: &str, local_depth: usize, global: &mut GlobalHistory) -> BackStep {
    let action = history::decide_back(identity, local_depth, global.last());
    match action {
        BackAction::CrossDoc => match global.pop() {
            Some(entry) => BackStep::CrossDoc(entry),
            None => BackStep::None,
        },
        BackAction::Local => BackStep::Local,
        BackAction::None => BackStep::None,
    }
}

#[allow(clippy::too_many_arguments)]
fn stack_search(
    engine: &PdfEngine,
    password: Option<&str>,
    sessions: &[DocSession],
    active_idx: usize,
    query: &str,
    total_limit: usize,
    per_doc_limit: usize,
    deadline: Instant,
) -> StackSearchResult {
    let mut result = StackSearchResult {
        hits: Vec::new(),
        truncated: false,
        searched: 0,
        skipped: 0,
    };
    let trimmed = query.trim();
    if sessions.is_empty() || trimmed.is_empty() || total_limit == 0 {
        return result;
    }

    let mut order: Vec<usize> = Vec::with_capacity(sessions.len());
    if active_idx < sessions.len() {
        order.push(active_idx);
    }
    order.extend((0..sessions.len()).filter(|&index| index != active_idx));

    let mut cursor = 0usize;
    while cursor < order.len() {
        if Instant::now() >= deadline || result.hits.len() >= total_limit {
            result.truncated = true;
            result.skipped += order.len() - cursor;
            break;
        }
        let index = order[cursor];
        let session = &sessions[index];
        match engine.open(&session.abs_path, password) {
            Ok(pdf) => {
                let remaining = total_limit
                    .saturating_sub(result.hits.len())
                    .min(per_doc_limit);
                let budget = SearchBudget {
                    max_hits: remaining,
                    deadline,
                };
                let (hits, doc_truncated) = search_document_limited(&pdf, trimmed, &budget);
                for hit in &hits {
                    if Instant::now() >= deadline {
                        result.truncated = true;
                        break;
                    }
                    result.hits.push(StackHit {
                        doc: index,
                        state_key: session.source.state_key.clone(),
                        title: session.title(),
                        page: hit.page_index.max(0) as usize,
                        norm_y: hit.norm_y0.clamp(0.0, 1.0),
                        snippet: hit_snippet(&pdf, hit, 160),
                    });
                }
                result.searched += 1;
                if doc_truncated {
                    result.truncated = true;
                }
            }
            Err(_) => {
                result.skipped += 1;
            }
        }
        cursor += 1;
    }

    result
}

fn trim_search_json(v: &mut serde_json::Value, max_bytes: usize) -> bool {
    let mut trimmed = false;
    loop {
        let len = serde_json::to_vec(v).map(|bytes| bytes.len()).unwrap_or(0);
        if len <= max_bytes {
            break;
        }
        let popped = match v.get_mut("hits").and_then(|hits| hits.as_array_mut()) {
            Some(hits) => hits.pop().is_some(),
            None => false,
        };
        if !popped {
            break;
        }
        trimmed = true;
        if let Some(object) = v.as_object_mut() {
            object.insert("truncated".to_string(), serde_json::Value::Bool(true));
        }
    }
    trimmed
}

#[allow(clippy::too_many_arguments)]
fn dispatch_link_action(
    action: LinkAction,
    background: bool,
    sessions: &[DocSession],
    active_idx: usize,
    origin: GlobalJump,
    global: &mut GlobalHistory,
    worker: &mut FetchWorker,
    resolver: &Resolver,
) -> LinkOutcome {
    match action {
        LinkAction::Jump { page, norm_y } => LinkOutcome::JumpTo { page, norm_y },
        LinkAction::Copy { text } => {
            let shown = term_text::sanitize(&text, 60);
            match copy_to_clipboard(&mut io::stdout(), &text) {
                Ok(()) => LinkOutcome::Message(format!("copied {shown}")),
                Err(err) => LinkOutcome::Message(format!("failed to copy: {err}")),
            }
        }
        LinkAction::External { url } => {
            let shown = crate::source::redact_url(&url);
            if background {
                return match copy_to_clipboard(&mut io::stdout(), &url) {
                    Ok(()) => LinkOutcome::Message("copied url".to_string()),
                    Err(err) => LinkOutcome::Message(format!("failed to copy url: {err}")),
                };
            }
            match open_external_url(&url) {
                Ok(()) => LinkOutcome::Message(format!("opened {shown}")),
                Err(_) => match copy_to_clipboard(&mut io::stdout(), &url) {
                    Ok(()) => LinkOutcome::Message(format!("copied {shown}")),
                    Err(err) => LinkOutcome::Message(format!("failed to open link: {err}")),
                },
            }
        }
        LinkAction::OpenInHoja { target, identity } => {
            if let Some(found) = find_session_by_identity(sessions, &identity) {
                if found == active_idx {
                    return LinkOutcome::Message("already viewing this document".to_string());
                }
                if background {
                    return LinkOutcome::SeenElsewhere(found);
                }
                global.push(HistoryEntry {
                    from: origin,
                    to_identity: identity,
                    to_local_depth: sessions[found].jump_stack.len(),
                });
                return LinkOutcome::FocusSession(found);
            }
            let intent = if background {
                OpenIntent::Background
            } else {
                OpenIntent::Foreground
            };
            let shown = crate::source::redact_url(&target);
            match worker.submit(
                &target,
                &identity,
                intent,
                Some(origin),
                OpenExtras::default(),
                resolver.clone(),
            ) {
                SubmitOutcome::Queued(_) => LinkOutcome::Message(format!("fetching {shown}...")),
                SubmitOutcome::AlreadyInFlight(_) => {
                    LinkOutcome::Message(format!("already fetching {shown}"))
                }
                SubmitOutcome::Busy => LinkOutcome::Message("fetch queue full (4 max)".to_string()),
            }
        }
    }
}

fn apply_open_extras(ctx: &CtlCtx<'_>, session: &mut DocSession, extras: &OpenExtras) {
    if !session.loaded {
        return;
    }
    if let Some(page) = extras.page
        && page >= 1
        && page <= session.total_pages
    {
        set_session_anchor(
            session,
            (page - 1) as usize,
            0.0,
            ctx.view_w,
            ctx.view_h,
            ctx.metrics,
        );
    }
    if let Some(phrase) = extras
        .find
        .as_deref()
        .map(str::trim)
        .filter(|phrase| !phrase.is_empty())
    {
        run_find(ctx, session, phrase);
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_fetch_done(
    ctx: &CtlCtx<'_>,
    done: FetchDone,
    sessions: &mut Vec<DocSession>,
    active_idx: &mut usize,
    next_doc_gen: &mut u32,
    global: &mut GlobalHistory,
    prev_idx: &mut Option<usize>,
    toast: &mut Option<(String, Instant)>,
    note_editor_active: bool,
    reading_mode: bool,
    drag_active: bool,
) -> bool {
    let FetchDone {
        target,
        intent,
        origin,
        extras,
        result,
        ..
    } = done;
    let resolved = match result {
        Ok(resolved) => resolved,
        Err(err_msg) => {
            let origin_matches = match origin.as_ref() {
                Some(origin) => origin.state_key == sessions[*active_idx].source.state_key,
                None => true,
            };
            if intent == OpenIntent::Foreground
                && reading_mode
                && !drag_active
                && origin_matches
                && links::is_article_url(&target)
                && !links::is_document_url(&target)
            {
                let msg = match open_external_url(&target) {
                    Ok(()) => "article fetch failed · opened in browser".to_string(),
                    Err(_) => match copy_to_clipboard(&mut io::stdout(), &target) {
                        Ok(()) => "article fetch failed · copied url".to_string(),
                        Err(err) => format!("article fetch failed: {err}"),
                    },
                };
                *toast = Some((msg, Instant::now() + Duration::from_secs(4)));
            } else {
                *toast = Some((
                    format!("open failed: {}", term_text::sanitize(&err_msg, 120)),
                    Instant::now() + Duration::from_secs(4),
                ));
            }
            return false;
        }
    };

    let resolved_identity = links::session_identity(&resolved.state_key);
    let target_idx = match find_session_by_identity(sessions, &resolved_identity) {
        Some(index) => Some(index),
        None => match add_session(ctx, sessions, next_doc_gen, resolved) {
            Ok(index) => Some(index),
            Err(err) => {
                *toast = Some((
                    format!("open failed: {err:#}"),
                    Instant::now() + Duration::from_secs(4),
                ));
                None
            }
        },
    };
    let Some(index) = target_idx else {
        return false;
    };

    let focus = intent == OpenIntent::Foreground
        && !note_editor_active
        && reading_mode
        && !drag_active
        && (origin.is_none()
            || origin
                .as_ref()
                .is_some_and(|o| o.state_key == sessions[*active_idx].source.state_key));
    if focus {
        if let Some(origin) = origin
            && index != *active_idx
        {
            global.push(HistoryEntry {
                from: origin,
                to_identity: resolved_identity,
                to_local_depth: sessions[index].jump_stack.len(),
            });
        }
        if index != *active_idx {
            *prev_idx = Some(*active_idx);
            *active_idx = index;
        }
        sessions[*active_idx].unseen_by = None;
        apply_open_extras(ctx, &mut sessions[*active_idx], &extras);
        *toast = Some((
            format!("opened {}", sessions[*active_idx].title()),
            Instant::now() + Duration::from_secs(2),
        ));
        true
    } else {
        sessions[index].unseen_by = Some(extras.by.clone().unwrap_or_else(|| "link".to_string()));
        apply_open_extras(ctx, &mut sessions[index], &extras);
        let title = term_text::sanitize(&sessions[index].title(), 60);
        *toast = Some((
            format!("+ {title} · b to open"),
            Instant::now() + Duration::from_secs(3),
        ));
        false
    }
}

struct CtlCtx<'a> {
    engine: &'a PdfEngine,
    password: &'a Option<String>,
    annot_dir: Option<&'a Path>,
    shelf_dir: &'a Path,
    stack_name: &'a str,
    metrics: TerminalMetrics,
    view_w: u32,
    view_h: u32,
}

pub fn run_reader(
    sources: &[ResolvedSource],
    start_paper_mode: bool,
    watch: bool,
    password: Option<String>,
    start_perf_hud: bool,
) -> Result<()> {
    if sources.is_empty() {
        bail!("no documents to open");
    }
    let engine = PdfEngine::load()?;
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let repo_root = shelf::detect_repo_root(&cwd);
    let shelf_dir = shelf::stacks_dir()?;
    let stack_key = shelf::stack_key_for_dir(&cwd);
    let stack_name = shelf::stack_name_for_dir(&cwd);
    let stack = shelf::load_stack(&shelf_dir, &stack_key);
    let annot_dir = Some(annotations::annotations_dir()?);
    let boot = TerminalMetrics::settle_initial(Duration::from_millis(140));
    let boot_canvas_rows = boot.rows.saturating_sub(1).max(1);
    let boot_view_w = (boot.cols as u32 * boot.cell_w).max(1);
    let boot_view_h = (boot_canvas_rows as u32 * boot.cell_h).max(1);

    let mut sessions: Vec<DocSession> = Vec::with_capacity(sources.len());
    let mut next_doc_gen: u32 = 1;
    let mut warnings: Vec<String> = Vec::new();
    for source in sources {
        let doc_gen_value = next_doc_gen;
        next_doc_gen = next_doc_gen.wrapping_add(1).max(1);
        sessions.push(DocSession::placeholder(
            source.clone(),
            start_paper_mode,
            watch,
            doc_gen_value,
            boot_view_w,
            boot_view_h,
            boot,
        ));
    }

    // Eagerly hydrate only the active document at boot so opening 20-50+ PDFs starts in ~300 ms;
    // remaining documents hydrate lazily on switch or one-by-one during idle ticks.
    let mut active_idx = stack.active_index.min(sessions.len() - 1);
    let mut doc = loop {
        match sessions[active_idx].ensure_loaded(
            &engine,
            password.as_deref(),
            annot_dir.as_deref(),
            boot_view_w,
            boot_view_h,
            boot,
        ) {
            Ok((Some(pdf), mut warns)) => {
                warnings.append(&mut warns);
                break pdf;
            }
            Ok((None, _)) => {
                break engine.open(&sessions[active_idx].abs_path, password.as_deref())?;
            }
            Err(err) => {
                if sessions.len() == 1 {
                    return Err(err);
                }
                let bad = sessions.remove(active_idx);
                warnings.push(format!("skipped {}: {err:#}", bad.source.display_title));
                active_idx = active_idx.min(sessions.len() - 1);
            }
        }
    };
    let mut prev_idx: Option<usize> = None;
    let mut opened_key = sessions[active_idx].source.state_key.clone();
    let mut opened_gen = sessions[active_idx].doc_gen;
    let mut theme = probe_theme(Duration::from_millis(150));
    let mut presenter = KittyPresenter::new(probe_kitty_transport(Duration::from_millis(100)));
    let mut perf_hud = start_perf_hud;
    let mut frame_instants: std::collections::VecDeque<Instant> =
        std::collections::VecDeque::with_capacity(256);
    let mut smooth_target: Option<f64> = None;
    let mut smooth_pos: f64 = 0.0;
    let mut smooth_doc_gen: u32 = 0;
    let mut smooth_last_tick = Instant::now();
    let mut next_anim_at = Instant::now();
    let mut mode = Mode::Reading;
    let mut tool = ToolMode::Read;
    let mut last_text_sel: Option<TextSelection> = None;
    let mut color = HighlightColor::Amber;
    let mut cache = PageCache::new(8, 192 * 1024 * 1024);
    let mut gpu_strip: Option<GpuStrip> = None;
    let mut next_gpu_strip: Option<GpuStrip> = None;
    let mut strip_worker = StripWorker::spawn();
    let mut last_rail_sig: Option<(usize, usize, bool, usize, u16)> = None;
    let mut undo_annot: Option<UndoEntry> = None;
    let mut toast: Option<(String, Instant)> = warnings
        .first()
        .map(|msg| (msg.clone(), Instant::now() + Duration::from_secs(5)));
    let mut rail_pinned = false;
    let mut rail_visible = false;
    let mut rail_focused = false;
    let mut rail_selected_doc = active_idx;
    let mut agent_hidden = false;
    let mut view_buf: Vec<u8> = Vec::new();
    let mut last_scroll_dir: i8 = 1;
    let mut last_input_at = Instant::now() - Duration::from_secs(1);
    let mut need_clear = true;
    let mut need_draw = true;
    let mut shown_id: Option<u32> = None;
    let mut next_id: u32 = 1;
    let mut drag: Option<DragState> = None;
    let mut scroll_delta_ticks: i32 = 0;
    let mut should_quit = false;
    let mut last_watch_poll = Instant::now();
    let mut last_annot_poll = Instant::now();

    let fetch_resolver: Resolver = std::sync::Arc::new(|target: &str, cancel: &CancelToken| {
        resolve_source_with(target, &ResolveOptions::tui(cancel))
    });
    let mut fetch_worker = FetchWorker::new();
    let mut global_history = GlobalHistory::default();
    let mut link_cache: HashMap<(u32, usize), Vec<PageLink>> = HashMap::new();
    let mut link_cache_gen: u32 = 0;
    let mut burst_gate = crate::burst::BurstGate::default();
    let mut last_stack_query = String::new();

    let run_dir = ctl::run_dir().ok();
    let mut server: Option<CtlServer> = None;
    if let Some(dir) = run_dir.as_deref() {
        let entry = LiveReaderEntry {
            pid: 0,
            sock_path: String::new(),
            stack_key: stack_key.clone(),
            stack_name: stack_name.clone(),
            repo_root: repo_root.to_string_lossy().to_string(),
            cwd: cwd.to_string_lossy().to_string(),
            rex_block: env_block("REX_BLOCK"),
            anchor_block: env_block("HOJA_ANCHOR"),
            active_title: sessions[active_idx].title(),
            doc_count: sessions.len(),
            started_ms: now_ms(),
            last_focus_ms: now_ms(),
        };
        server = CtlServer::start(dir, entry).ok();
    }
    persist_stack(&shelf_dir, &stack_key, &stack_name, &sessions, active_idx);
    let _ = shelf::record_recent(&shelf_dir, stack_entry_for(&sessions[active_idx]));

    let _guard = TerminalGuard::enter()?;
    let mut last_metrics: Option<TerminalMetrics> = None;

    loop {
        let metrics = TerminalMetrics::query();
        if last_metrics.is_some_and(|prev| prev != metrics) {
            burst_gate.reset();
            drag = None;
            smooth_target = None;
            need_clear = true;
            need_draw = true;
        }
        last_metrics = Some(metrics);
        let rail_cols = effective_rail_cols(metrics.cols, rail_pinned, rail_visible);
        rail_visible = rail_cols > 0;
        let canvas_cols = metrics.cols.saturating_sub(rail_cols).max(1);
        let canvas_rows = metrics.rows.saturating_sub(1).max(1);
        let view_w_px = (canvas_cols as u32 * metrics.cell_w).max(1);
        let view_h_px = (canvas_rows as u32 * metrics.cell_h).max(1);
        let wheel_step = (metrics.cell_h * 3 / 2).max(16) as u64;
        let key_step = (metrics.cell_h * 4).max(32) as u64;
        let half_y = (view_h_px as u64 / 2).max(key_step);
        let step_x = (metrics.cell_w * 8).max(32);

        if burst_gate.take_settled(Instant::now()) {
            need_draw = true;
        }

        if active_idx >= sessions.len() {
            active_idx = sessions.len() - 1;
        }
        rail_selected_doc = rail_selected_doc.min(sessions.len() - 1);

        let mut pending: Option<Pending> = None;
        let ctx = CtlCtx {
            engine: &engine,
            password: &password,
            annot_dir: annot_dir.as_deref(),
            shelf_dir: &shelf_dir,
            stack_name: &stack_name,
            metrics,
            view_w: view_w_px,
            view_h: view_h_px,
        };
        if let Some(ctl_server) = server.as_ref() {
            for _ in 0..MAX_CTL_PER_TICK {
                let Some((request, reply)) = ctl_server.poll_one() else {
                    break;
                };
                let ctl_origin = Some(session_origin(
                    &sessions[active_idx],
                    view_w_px,
                    view_h_px,
                    metrics,
                ));
                let response = handle_ctl_request(
                    &ctx,
                    request,
                    &mut sessions,
                    &mut active_idx,
                    &mut next_doc_gen,
                    &mut toast,
                    matches!(mode, Mode::NoteInput { .. }),
                    &mut fetch_worker,
                    &fetch_resolver,
                    ctl_origin,
                    &mut global_history,
                );
                let _ = reply.send(&response);
                need_draw = true;
                need_clear = true;
            }
            let _ = ctl_server.update_index(|entry| {
                entry.active_title = sessions[active_idx].title();
                entry.doc_count = sessions.len();
            });
            if active_idx >= sessions.len() {
                active_idx = sessions.len() - 1;
            }
            rail_selected_doc = rail_selected_doc.min(sessions.len() - 1);
        }

        while let Some(done) = fetch_worker.poll() {
            if apply_fetch_done(
                &ctx,
                done,
                &mut sessions,
                &mut active_idx,
                &mut next_doc_gen,
                &mut global_history,
                &mut prev_idx,
                &mut toast,
                matches!(mode, Mode::NoteInput { .. }),
                matches!(mode, Mode::Reading),
                drag.is_some(),
            ) {
                rail_selected_doc = active_idx;
                need_clear = true;
            }
            need_draw = true;
            if let Some(ctl_server) = server.as_ref() {
                let _ = ctl_server.update_index(|entry| {
                    entry.active_title = sessions[active_idx].title();
                    entry.doc_count = sessions.len();
                });
            }
            persist_stack(&shelf_dir, &stack_key, &stack_name, &sessions, active_idx);
            let _ = shelf::record_recent(&shelf_dir, stack_entry_for(&sessions[active_idx]));
        }
        if active_idx >= sessions.len() {
            active_idx = sessions.len() - 1;
        }
        rail_selected_doc = rail_selected_doc.min(sessions.len() - 1);

        let want_key = sessions[active_idx].source.state_key.clone();
        let want_gen = sessions[active_idx].doc_gen;
        if opened_key != want_key || opened_gen != want_gen || !sessions[active_idx].loaded {
            let res = sessions[active_idx]
                .ensure_loaded(
                    &engine,
                    password.as_deref(),
                    annot_dir.as_deref(),
                    view_w_px,
                    view_h_px,
                    metrics,
                )
                .and_then(|(maybe_pdf, _)| match maybe_pdf {
                    Some(pdf) => Ok(pdf),
                    None => engine.open(&sessions[active_idx].abs_path, password.as_deref()),
                });
            match res {
                Ok(fresh) => {
                    doc = fresh;
                    opened_key = want_key;
                    opened_gen = want_gen;
                }
                Err(err) => {
                    toast = Some((
                        format!("open failed: {err:#}"),
                        Instant::now() + Duration::from_secs(4),
                    ));
                    match sessions
                        .iter()
                        .position(|session| session.source.state_key == opened_key)
                    {
                        Some(previous) => active_idx = previous,
                        None => {
                            opened_key = want_key;
                            opened_gen = want_gen;
                        }
                    }
                }
            }
        }
        sessions[active_idx].unseen_by = None;

        let mut total_pages: i32;
        let mut abs_path: PathBuf;
        let title: String;
        let mut dims: Vec<(f32, f32)>;
        let mut crops: DocCrops;
        let mut outline: Vec<OutlineEntry>;
        let source: ResolvedSource;
        let mut store: AnnotationStore;
        let mut agent_stores: Vec<(String, AnnotationStore)>;
        let mut view_mode: ViewMode;
        let mut fit_mode: FitMode;
        let mut crop_enabled: bool;
        let mut ink_mode: InkMode;
        let mut zoom: f32;
        let mut single_page: usize;
        let mut spread: SpreadMode;
        let mut doc_y: u64;
        let mut scroll_x: u32;
        let mut measured: Vec<Option<(u32, u32)>>;
        let mut doc_gen: u32;
        let mut jump_stack: Vec<ScrollAnchor>;
        let mut search_query: String;
        let mut search_hits: Vec<SearchHit>;
        let mut active_hit: usize;
        let watch: bool;
        let mut last_mtime: Option<SystemTime>;
        let mut last_view: (u32, u32, u16, u16);
        let annot_key: String;
        let mut layer_fp: Vec<(String, u64, u64)>;
        let seamless: bool;
        {
            let session = &mut sessions[active_idx];
            total_pages = session.total_pages;
            abs_path = session.abs_path.clone();
            title = session.title();
            dims = session.dims.clone();
            crops = session.crops.clone();
            outline = session.outline.clone();
            source = session.source.clone();
            store = std::mem::take(&mut session.human_store);
            agent_stores = std::mem::take(&mut session.agent_stores);
            view_mode = session.view_mode;
            fit_mode = session.fit_mode;
            crop_enabled = session.crop_enabled;
            ink_mode = session.ink_mode;
            zoom = (session.zoom * 1000.0).round() / 1000.0;
            single_page = session.single_page;
            spread = session.spread;
            doc_y = session.doc_y;
            scroll_x = session.scroll_x;
            measured = std::mem::take(&mut session.measured);
            doc_gen = session.doc_gen;
            jump_stack = std::mem::take(&mut session.jump_stack);
            search_query = std::mem::take(&mut session.search_query);
            search_hits = std::mem::take(&mut session.search_hits);
            active_hit = session.active_hit;
            watch = session.watch;
            last_mtime = session.last_mtime;
            last_view = session.last_view;
            annot_key = session.source.state_key.clone();
            layer_fp = std::mem::take(&mut session.layer_fp);
            seamless = session.seamless;
        }
        if link_cache_gen != doc_gen {
            link_cache.clear();
            link_cache_gen = doc_gen;
        }
        if drag.as_ref().is_some_and(|state| state.doc_gen != doc_gen) {
            drag = None;
        }
        if last_text_sel
            .as_ref()
            .is_some_and(|sel| sel.doc_gen != doc_gen)
        {
            last_text_sel = None;
        }
        macro_rules! adopt_commit {
            ($doc_key:expr, $layer:expr, $committed:expr) => {{
                if $doc_key == annot_key {
                    adopt_layer(&mut store, &mut agent_stores, $layer, $committed);
                    if let Some(dir) = annot_dir.as_deref() {
                        record_layer_fingerprint(
                            &mut layer_fp,
                            $layer,
                            layer_fingerprint_entry(dir, &annot_key, $layer),
                        );
                    }
                }
            }};
        }
        macro_rules! reload_layers_local {
            () => {{
                layer_fp = reload_local_layers(
                    annot_dir.as_deref(),
                    &annot_key,
                    &mut store,
                    &mut agent_stores,
                );
            }};
        }
        macro_rules! save_highlight {
            ($page:expr, $union:expr, $rects:expr, $quote:expr) => {{
                if store.read_only {
                    toast = Some((
                        "annotations are read-only".to_string(),
                        Instant::now() + Duration::from_secs(3),
                    ));
                } else {
                    let page_i = $page as i32;
                    let union: NormRect = $union;
                    let rects: Vec<NormRect> = $rects;
                    let quote: String = $quote;
                    match annot_dir.as_deref() {
                        Some(dir) => match annotations::transact_layer(
                            dir,
                            &annot_key,
                            HUMAN_LAYER,
                            |disk| {
                                if rects.is_empty() {
                                    disk.add(
                                        page_i,
                                        AnnotKind::Highlight,
                                        color,
                                        union,
                                        &quote,
                                        "",
                                        now_ms(),
                                    );
                                } else {
                                    disk.add_with_rects(
                                        page_i,
                                        AnnotKind::Highlight,
                                        color,
                                        union,
                                        rects.clone(),
                                        &quote,
                                        "",
                                        now_ms(),
                                    );
                                }
                                Ok(())
                            },
                        ) {
                            Ok(((), committed)) => {
                                adopt_commit!(annot_key.clone(), HUMAN_LAYER, committed);
                                toast = Some((
                                    "highlight saved · click it to edit/delete · t drawer"
                                        .to_string(),
                                    Instant::now() + Duration::from_secs(3),
                                ));
                            }
                            Err(err) => {
                                toast = Some((
                                    format!("save failed: {err:#}"),
                                    Instant::now() + Duration::from_secs(4),
                                ));
                            }
                        },
                        None => {
                            toast = Some((
                                "annotations directory unavailable".to_string(),
                                Instant::now() + Duration::from_secs(4),
                            ));
                        }
                    }
                }
                need_draw = true;
            }};
        }
        macro_rules! rebuild_layout {
            () => {{
                let spread_now = if seamless {
                    SpreadMode::Single
                } else {
                    effective_spread_for(spread, view_mode, metrics.cols)
                };
                StripLayout::build_spread(
                    &dims,
                    &crops,
                    crop_enabled,
                    &measured,
                    view_w_px,
                    view_h_px,
                    fit_mode,
                    zoom,
                    gap_for_session(metrics, view_mode, seamless),
                    view_mode,
                    single_page,
                    spread_now,
                    spread_gutter_for(metrics, spread_now),
                )
            }};
        }

        let mut layout = rebuild_layout!();

        macro_rules! relayout_keep_center {
            ($preserve_x:expr) => {{
                let center = layout.center_anchor(doc_y, view_h_px);
                let old_scroll_x = if $preserve_x { scroll_x } else { 0 };
                let old_strip_w = if $preserve_x { layout.strip_w } else { 0 };
                layout = rebuild_layout!();
                doc_y = layout
                    .doc_y_for_center(center, view_h_px)
                    .min(layout.max_scroll_y(view_h_px));
                scroll_x = if $preserve_x {
                    StripLayout::preserve_scroll_x(
                        old_scroll_x,
                        old_strip_w,
                        view_w_px,
                        layout.strip_w,
                        view_w_px,
                    )
                } else {
                    0
                };
                need_clear = true;
                need_draw = true;
            }};
        }

        macro_rules! rebuild_single {
            ($target:expr) => {{
                layout = rebuild_layout!();
                doc_y = ($target).min(layout.max_scroll_y(view_h_px));
                scroll_x = 0;
                need_clear = true;
            }};
        }

        macro_rules! goto_page_top {
            ($page:expr) => {{
                let target_page = ($page).min(total_pages as usize - 1);
                jump_stack.push(layout.top_anchor(doc_y));
                if view_mode == ViewMode::Single {
                    single_page = target_page;
                    rebuild_single!(0u64);
                    need_draw = true;
                } else {
                    let max = layout.max_scroll_y(view_h_px);
                    doc_y = layout.page_top(target_page).min(max);
                    need_draw = true;
                }
            }};
        }

        macro_rules! apply_scroll {
            ($outcome:expr) => {{
                match $outcome {
                    ScrollOutcome::Moved => {
                        need_draw = true;
                    }
                    ScrollOutcome::PageNext => {
                        if single_page + 1 < total_pages as usize {
                            single_page += 1;
                            rebuild_single!(0u64);
                            need_draw = true;
                        }
                    }
                    ScrollOutcome::PagePrev => {
                        if single_page > 0 {
                            single_page -= 1;
                            layout = rebuild_layout!();
                            scroll_x = 0;
                            need_clear = true;
                            doc_y = layout.max_scroll_y(view_h_px);
                            need_draw = true;
                        }
                    }
                    ScrollOutcome::None => {}
                }
            }};
        }

        if last_watch_poll.elapsed() >= Duration::from_millis(WATCH_POLL_MS) {
            last_watch_poll = Instant::now();
            if watch && let Some(watch_path) = source.watch_path.as_deref() {
                let current_mtime = file_mtime(watch_path);
                if current_mtime.is_some() && current_mtime != last_mtime {
                    last_mtime = current_mtime;
                    let compiled = crate::compile::recompile(source.kind, watch_path);
                    match compiled.and_then(|pdf| {
                        engine.open(&pdf, password.as_deref()).map(|doc| (pdf, doc))
                    }) {
                        Ok((pdf_path, new_doc)) => {
                            let new_total = new_doc.pages().len();
                            if new_total > 0 {
                                let anchor = layout.top_anchor(doc_y);
                                doc = new_doc;
                                total_pages = new_total;
                                abs_path = pdf_path;
                                doc_gen = next_doc_gen;
                                next_doc_gen = next_doc_gen.wrapping_add(1).max(1);
                                let (new_crops, new_outline) =
                                    load_or_compute_doc_meta(&abs_path, &doc);
                                dims = page_dimensions_pt(&doc);
                                crops = new_crops;
                                outline = new_outline;
                                measured = vec![None; total_pages as usize];
                                cache.clear();
                                drag = None;
                                store.page_count = total_pages;
                                opened_gen = doc_gen;
                                single_page = single_page.min(total_pages as usize - 1);
                                layout = rebuild_layout!();
                                doc_y = layout
                                    .doc_y_for_top(ScrollAnchor {
                                        page: anchor.page.min(total_pages as usize - 1),
                                        frac: anchor.frac,
                                    })
                                    .min(layout.max_scroll_y(view_h_px));
                                scroll_x = scroll_x.min(layout.max_scroll_x(view_w_px));
                                if !search_query.is_empty() {
                                    search_hits = search_document(&doc, &search_query);
                                    active_hit =
                                        active_hit.min(search_hits.len().saturating_sub(1));
                                }
                                last_view = (view_w_px, view_h_px, metrics.cols, canvas_rows);
                                toast = Some((
                                    "reloaded".to_string(),
                                    Instant::now() + Duration::from_secs(2),
                                ));
                            }
                            need_clear = true;
                            need_draw = true;
                        }
                        Err(err) => {
                            let msg = err
                                .to_string()
                                .lines()
                                .next()
                                .unwrap_or("compile error")
                                .to_string();
                            toast = Some((msg, Instant::now() + Duration::from_secs(6)));
                            need_draw = true;
                        }
                    }
                }
            }
        }

        if last_annot_poll.elapsed() >= Duration::from_millis(ANNOT_POLL_MS) {
            last_annot_poll = Instant::now();
            if let Some(dir) = annot_dir.as_deref() {
                let fingerprint = annotations::layer_mtime_fingerprint(dir, &annot_key);
                if fingerprint != layer_fp {
                    reload_layers_local!();
                    need_draw = true;
                }
            }
        }

        let view_key = (view_w_px, view_h_px, metrics.cols, canvas_rows);
        if view_key != last_view {
            let center = layout.center_anchor(doc_y, last_view.1);
            let old_strip_w = layout.strip_w;
            measured = vec![None; total_pages as usize];
            layout = rebuild_layout!();
            doc_y = layout
                .doc_y_for_center(center, view_h_px)
                .min(layout.max_scroll_y(view_h_px));
            scroll_x = StripLayout::preserve_scroll_x(
                scroll_x,
                old_strip_w,
                last_view.0,
                layout.strip_w,
                view_w_px,
            );
            last_view = view_key;
            need_clear = true;
            need_draw = true;
        }

        if let Some((_, expires)) = &toast
            && Instant::now() >= *expires
        {
            toast = None;
            need_draw = true;
        }

        let crop_on = crop_enabled;
        let active_crop = |page: usize| -> CropBox {
            if crop_on {
                crops.for_page(page as i32)
            } else {
                CropBox::full()
            }
        };

        macro_rules! jump_to_location {
            ($page:expr, $norm_y:expr) => {{
                let target_page = $page;
                if target_page >= total_pages as usize {
                    toast = Some((
                        "page out of range".to_string(),
                        Instant::now() + Duration::from_secs(2),
                    ));
                } else {
                    jump_stack.push(layout.top_anchor(doc_y));
                    if view_mode == ViewMode::Single && single_page != target_page {
                        single_page = target_page;
                        layout = rebuild_layout!();
                    }
                    let slot = layout
                        .slot_for_page(target_page)
                        .and_then(|si| layout.slots.get(si))
                        .copied();
                    let crop = active_crop(target_page);
                    let cropped_y = slot
                        .map(|slot| {
                            let frac = (($norm_y - crop.top) / crop.height_frac()).clamp(0.0, 1.0);
                            (frac * slot.h.max(1) as f32).round() as u64
                        })
                        .unwrap_or(0);
                    let base = layout.page_top(target_page);
                    doc_y = base
                        .saturating_add(cropped_y)
                        .saturating_sub(view_h_px as u64 / 3)
                        .min(layout.max_scroll_y(view_h_px));
                }
            }};
        }

        macro_rules! run_link_action {
            ($action:expr, $background:expr) => {{
                let link_origin = current_origin(
                    &source.state_key,
                    &layout,
                    doc_y,
                    active_crop(layout.top_anchor(doc_y).page),
                );
                match dispatch_link_action(
                    $action,
                    $background,
                    &sessions,
                    active_idx,
                    link_origin,
                    &mut global_history,
                    &mut fetch_worker,
                    &fetch_resolver,
                ) {
                    LinkOutcome::JumpTo { page, norm_y } => jump_to_location!(page, norm_y),
                    LinkOutcome::FocusSession(index) => {
                        if index < sessions.len() {
                            pending = Some(Pending::SwitchTo(index));
                        }
                    }
                    LinkOutcome::SeenElsewhere(index) => {
                        if index < sessions.len() {
                            sessions[index].unseen_by = Some("link".to_string());
                            toast = Some((
                                "already in stack · b to open".to_string(),
                                Instant::now() + Duration::from_secs(3),
                            ));
                        }
                    }
                    LinkOutcome::Message(message) => {
                        toast = Some((message, Instant::now() + Duration::from_secs(3)));
                    }
                }
            }};
        }

        if let Mode::AnnotView { doc_key, layer, id } = &mode
            && *doc_key == annot_key
            && layer_lookup(layer, &store, &agent_stores, *id).is_none()
        {
            mode = Mode::Reading;
            need_draw = true;
        }

        match &mode {
            Mode::Outline { filter, selected } => {
                if need_draw {
                    let matches = filtered_outline(&outline, filter);
                    let rows: Vec<ListRow> = matches
                        .iter()
                        .map(|entry| ListRow {
                            left: format!("{}{}", "  ".repeat(entry.depth.min(4)), entry.title),
                            right: format!("p {}", entry.page_index + 1),
                            chip: None,
                        })
                        .collect();
                    let header = format!(
                        " Outline ({}/{})  filter: {}_",
                        matches.len(),
                        outline.len(),
                        filter
                    );
                    let mut out = io::stdout();
                    out.write_all(b"\x1b[?2026h")?;
                    if let Some(old) = shown_id.take() {
                        delete_image(&mut out, old)?;
                    }
                    draw_list_modal(
                        &mut out,
                        metrics,
                        theme,
                        &header,
                        &rows,
                        *selected,
                        "(no outline entries match)",
                        " type to filter · ↑↓ move · Enter jump · Esc close ",
                    )?;
                    out.write_all(b"\x1b[?2026l")?;
                    out.flush()?;
                    need_draw = false;
                }
            }
            Mode::Help { scroll } => {
                if need_draw {
                    let mut out = io::stdout();
                    out.write_all(b"\x1b[?2026h")?;
                    if let Some(old) = shown_id.take() {
                        delete_image(&mut out, old)?;
                    }
                    draw_help_overlay(&mut out, metrics, theme, *scroll)?;
                    out.write_all(b"\x1b[?2026l")?;
                    out.flush()?;
                    need_draw = false;
                }
            }
            Mode::Annotations {
                filter,
                filtering,
                selected,
                author_filter,
                confirm_delete,
            } => {
                if need_draw {
                    let entries = drawer_entries(&store, &agent_stores, filter, *author_filter);
                    let total = store.items.len()
                        + agent_stores
                            .iter()
                            .map(|(_, layer)| layer.items.len())
                            .sum::<usize>();
                    let rows: Vec<ListRow> = entries
                        .iter()
                        .map(|(layer, annot)| {
                            let badge = match annot.kind {
                                AnnotKind::Note => "NOTE",
                                AnnotKind::Highlight => {
                                    if annot.style == AnnotStyle::Underline {
                                        "UL"
                                    } else {
                                        "HL"
                                    }
                                }
                            };
                            let left = match annot.kind {
                                AnnotKind::Note => {
                                    let mut text = if annot.note.trim().is_empty() {
                                        "(note)".to_string()
                                    } else {
                                        annot.note.clone()
                                    };
                                    if text.chars().count() < 48 && !annot.quote.is_empty() {
                                        text.push_str(&format!(
                                            " — {}",
                                            term_text::sanitize(&annot.quote, 40)
                                        ));
                                    }
                                    text
                                }
                                AnnotKind::Highlight => {
                                    if annot.quote.trim().is_empty() {
                                        "(region)".to_string()
                                    } else {
                                        annot.quote.clone()
                                    }
                                }
                            };
                            let right = if layer == HUMAN_LAYER {
                                format!("p {}", annot.page + 1)
                            } else {
                                format!("{layer}  p {}", annot.page + 1)
                            };
                            ListRow {
                                left,
                                right,
                                chip: Some((badge.to_string(), annot.highlight_color().rgb())),
                            }
                        })
                        .collect();
                    let filter_bit = if *filtering {
                        format!("filter: {}_", filter)
                    } else if !filter.is_empty() {
                        format!("[/{}]", filter)
                    } else {
                        String::new()
                    };
                    let confirm_bit = if confirm_delete.is_some() {
                        "  [press d again to delete]"
                    } else {
                        ""
                    };
                    let header = format!(
                        " Annotations ({}/{}) [{}] {}{}",
                        rows.len(),
                        total,
                        author_filter.label(),
                        filter_bit,
                        confirm_bit
                    );
                    let base_footer = if *filtering {
                        " type to filter · Enter done · Esc clear "
                    } else {
                        " Enter jump · e edit · k keep · dd delete · a filter · u undo · y export md · / filter · Esc close "
                    };
                    let footer = match toast.as_ref() {
                        Some((msg, _)) => format!(" {msg} ·{base_footer}"),
                        None => base_footer.to_string(),
                    };
                    let mut out = io::stdout();
                    out.write_all(b"\x1b[?2026h")?;
                    if let Some(old) = shown_id.take() {
                        delete_image(&mut out, old)?;
                    }
                    draw_list_modal(
                        &mut out,
                        metrics,
                        theme,
                        &header,
                        &rows,
                        *selected,
                        "no highlights or notes yet",
                        &footer,
                    )?;
                    out.write_all(b"\x1b[?2026l")?;
                    out.flush()?;
                    need_draw = false;
                }
            }
            Mode::AnnotView { doc_key, layer, id } => {
                if need_draw {
                    let found = if *doc_key == annot_key {
                        layer_lookup(layer, &store, &agent_stores, *id)
                    } else {
                        sessions
                            .iter()
                            .find(|session| session.source.state_key == *doc_key)
                            .and_then(|session| {
                                layer_lookup(
                                    layer,
                                    &session.human_store,
                                    &session.agent_stores,
                                    *id,
                                )
                            })
                    };
                    if let Some(annot) = found {
                        let kind_label = match annot.kind {
                            AnnotKind::Highlight => "HL",
                            AnnotKind::Note => "NOTE",
                        };
                        let card = AnnotCard {
                            kind_label,
                            color_name: &annot.color,
                            color_rgb: annot.highlight_color().rgb(),
                            page_1: annot.page + 1,
                            quote: &annot.quote,
                            note: &annot.note,
                            read_only: store.read_only,
                        };
                        let author = (layer != HUMAN_LAYER).then_some(layer.as_str());
                        let mut out = io::stdout();
                        out.write_all(b"\x1b[?2026h")?;
                        if let Some(old) = shown_id.take() {
                            delete_image(&mut out, old)?;
                        }
                        draw_annot_card_ex(
                            &mut out,
                            metrics,
                            theme,
                            &card,
                            author,
                            annot.batch.as_deref(),
                        )?;
                        out.write_all(b"\x1b[?2026l")?;
                        out.flush()?;
                        need_draw = false;
                    }
                }
            }
            Mode::Docs { filter, selected } => {
                if need_draw {
                    let active_page_1 = layout.center_page(doc_y, view_h_px) + 1;
                    let active_notes = store.items.len()
                        + agent_stores
                            .iter()
                            .map(|(_, s)| s.items.len())
                            .sum::<usize>();
                    let rows = docs_rows(
                        &sessions,
                        active_idx,
                        active_page_1,
                        active_notes,
                        &shelf_dir,
                        &cwd,
                        filter.as_str(),
                    );
                    let list: Vec<ListRow> = rows.iter().map(|(row, _)| row.clone()).collect();
                    let header = format!(
                        " Documents · {} open ({})  filter: {}_",
                        sessions.len(),
                        list.len(),
                        filter
                    );
                    let mut out = io::stdout();
                    out.write_all(b"\x1b[?2026h")?;
                    if let Some(old) = shown_id.take() {
                        delete_image(&mut out, old)?;
                    }
                    draw_list_modal(
                        &mut out,
                        metrics,
                        theme,
                        &header,
                        &list,
                        *selected,
                        "(no matching documents)",
                        " type to filter · ↑↓ move · Enter open · Ctrl+X close · Esc cancel ",
                    )?;
                    out.write_all(b"\x1b[?2026l")?;
                    out.flush()?;
                    need_draw = false;
                }
            }
            Mode::StackAnnotations { selected } => {
                if need_draw {
                    let rows = stack_rows(&sessions, active_idx, &store, &agent_stores);
                    let list: Vec<ListRow> = rows.iter().map(|(row, _)| row.clone()).collect();
                    let header = format!(
                        " Stack annotations ({}) across {} docs",
                        list.len(),
                        sessions.len()
                    );
                    let mut out = io::stdout();
                    out.write_all(b"\x1b[?2026h")?;
                    if let Some(old) = shown_id.take() {
                        delete_image(&mut out, old)?;
                    }
                    draw_list_modal(
                        &mut out,
                        metrics,
                        theme,
                        &header,
                        &list,
                        *selected,
                        "(no annotations in this stack yet)",
                        " ↑↓ move · Enter open doc + jump · Esc close ",
                    )?;
                    out.write_all(b"\x1b[?2026l")?;
                    out.flush()?;
                    need_draw = false;
                }
            }
            Mode::StackSearch {
                query,
                editing,
                rows,
                selected,
                status,
            } => {
                if need_draw {
                    let list: Vec<ListRow> = rows
                        .iter()
                        .map(|hit| ListRow {
                            left: format!(
                                "{} · p {}",
                                term_text::sanitize(&hit.title, 60),
                                hit.page + 1
                            ),
                            right: term_text::sanitize(&hit.snippet, 48),
                            chip: Some((format!("{}", hit.doc + 1), HighlightColor::Sky.rgb())),
                        })
                        .collect();
                    let query_shown = term_text::sanitize(query, 200);
                    let header = if *editing {
                        format!(" Stack search · {}  query: {query_shown}_", status)
                    } else {
                        format!(" Stack search · {}  query: {query_shown}", status)
                    };
                    let footer = if *editing {
                        " type query · Enter search · Esc close "
                    } else {
                        " ↑↓ move · Enter jump · / edit query · Esc close "
                    };
                    let mut out = io::stdout();
                    out.write_all(b"\x1b[?2026h")?;
                    if let Some(old) = shown_id.take() {
                        delete_image(&mut out, old)?;
                    }
                    draw_list_modal(
                        &mut out,
                        metrics,
                        theme,
                        &header,
                        &list,
                        *selected,
                        "(no matches yet)",
                        footer,
                    )?;
                    out.write_all(b"\x1b[?2026l")?;
                    out.flush()?;
                    need_draw = false;
                }
            }
            Mode::Reading
            | Mode::SearchInput { .. }
            | Mode::NoteInput { .. }
            | Mode::LinkHints { .. } => {
                while let Some(maybe_ready) = strip_worker.poll_ready() {
                    if let Some(ready) = maybe_ready
                        && let Some(cur) = gpu_strip.as_ref()
                        && shown_id == Some(cur.image_id)
                        && ready.strip.doc_gen == doc_gen
                        && ready.strip.width == view_w_px
                        && ready.strip.scroll_x == scroll_x
                        && ready.strip.content_sig == cur.content_sig
                    {
                        let stdout = io::stdout();
                        let mut out = io::BufWriter::with_capacity(16 * 1024, stdout.lock());
                        if let Some(old_next) = next_gpu_strip.take() {
                            let _ = delete_image(&mut out, old_next.image_id);
                        }
                        if ready.prepared.emit(&mut out).is_ok() && out.flush().is_ok() {
                            next_gpu_strip = Some(ready.strip);
                        }
                    }
                }
                if smooth_doc_gen != doc_gen
                    || view_mode != ViewMode::Continuous
                    || !matches!(mode, Mode::Reading)
                {
                    smooth_target = None;
                } else if let Some(target) = smooth_target
                    && Instant::now() >= next_anim_at
                {
                    let max_y = layout.max_scroll_y(view_h_px) as f64;
                    let clamped_target = target.clamp(0.0, max_y);
                    let now = Instant::now();
                    let dt = smooth_last_tick.elapsed().as_secs_f64().clamp(0.001, 0.05);
                    smooth_last_tick = now;
                    next_anim_at = now + Duration::from_micros(8_000);
                    let diff = clamped_target - smooth_pos;
                    if diff.abs() < 0.75 {
                        smooth_pos = clamped_target;
                        let final_y = clamped_target.round() as u64;
                        if final_y != doc_y {
                            doc_y = final_y;
                            need_draw = true;
                        }
                        smooth_target = None;
                    } else {
                        let alpha = 1.0 - (-dt * 26.0).exp();
                        let mut step = diff * alpha;
                        if step.abs() < 1.0 {
                            step = diff.signum();
                        }
                        smooth_pos = (smooth_pos + step).clamp(0.0, max_y);
                        let next_y = smooth_pos.round() as u64;
                        if next_y != doc_y {
                            doc_y = next_y;
                            need_draw = true;
                        }
                    }
                }
                if need_draw {
                    if matches!(
                        &mode,
                        Mode::LinkHints { anchor, .. }
                            if *anchor != (doc_gen, doc_y, scroll_x, view_w_px, view_h_px)
                    ) {
                        mode = Mode::Reading;
                    }
                    let frame_t0 = Instant::now();
                    let zoom_milli = (zoom * 1000.0).round().max(1.0) as u32;
                    let is_link_hints = matches!(mode, Mode::LinkHints { .. });
                    let link_hints_sig = link_hints_signature(&mode);
                    let effective_spread = if seamless {
                        SpreadMode::Single
                    } else {
                        effective_spread_for(spread, view_mode, metrics.cols)
                    };
                    let content_sig = compute_strip_sig(
                        fit_mode,
                        crop_enabled,
                        ink_mode,
                        zoom_milli,
                        theme,
                        view_mode,
                        single_page,
                        rail_cols,
                        layout.total_h,
                        agent_hidden,
                        &search_query,
                        active_hit,
                        search_hits.len(),
                        &store,
                        &agent_stores,
                        drag.is_some(),
                        link_hints_sig,
                        effective_spread == SpreadMode::Dual,
                        layout.page_view_w,
                        text_selection_sig(last_text_sel.as_ref()),
                    );
                    let strip_matches = |strip: &GpuStrip| {
                        strip.doc_gen == doc_gen
                            && strip.width == view_w_px
                            && strip.scroll_x == scroll_x
                            && strip.content_sig == content_sig
                            && doc_y >= strip.y0
                            && doc_y.saturating_add(view_h_px as u64)
                                <= strip.y0.saturating_add(strip.height as u64)
                    };
                    let gpu_hit = if !need_clear
                        && drag.is_none()
                        && !is_link_hints
                        && let Some(strip) = gpu_strip.as_ref()
                        && shown_id == Some(strip.image_id)
                        && strip_matches(strip)
                    {
                        Some((strip.image_id, (doc_y - strip.y0) as u32, false))
                    } else if !need_clear
                        && drag.is_none()
                        && !is_link_hints
                        && shown_id.is_some()
                        && let Some(next_strip) = next_gpu_strip.as_ref()
                        && strip_matches(next_strip)
                    {
                        Some((next_strip.image_id, (doc_y - next_strip.y0) as u32, true))
                    } else {
                        None
                    };

                    let transport_tag: &'static str;
                    let stdout = io::stdout();
                    let mut out = io::BufWriter::with_capacity(64 * 1024, stdout.lock());
                    out.write_all(b"\x1b[?2026h")?;
                    if let Some((img_id, src_y, promoted)) = gpu_hit {
                        KittyPresenter::place_crop(
                            &mut out,
                            img_id,
                            1,
                            0,
                            src_y,
                            view_w_px,
                            view_h_px,
                            rail_cols,
                            0,
                            canvas_cols,
                            canvas_rows,
                        )?;
                        if promoted {
                            if let Some(old_id) = shown_id
                                && old_id != img_id
                            {
                                delete_image(&mut out, old_id)?;
                            }
                            shown_id = Some(img_id);
                            gpu_strip = next_gpu_strip.take();
                        }
                        transport_tag = "gpu";
                    } else {
                        if let Some(stale_next) = next_gpu_strip.take() {
                            delete_image(&mut out, stale_next.image_id)?;
                        }
                        let use_tall_strip = drag.is_none()
                            && !is_link_hints
                            && view_mode == ViewMode::Continuous
                            && presenter.transport() != KittyTransport::Direct
                            && layout.total_h > view_h_px as u64;
                        let (mut strip_y0, mut strip_h) = if use_tall_strip {
                            let max_by_mem =
                                ((32 * 1024 * 1024) / (view_w_px.max(1) * 4)).max(view_h_px);
                            let total_u32 = layout.total_h.min(u32::MAX as u64) as u32;
                            let target_h = view_h_px
                                .saturating_mul(3)
                                .min(max_by_mem)
                                .min(total_u32)
                                .max(view_h_px);
                            let slack = target_h.saturating_sub(view_h_px);
                            let above = if last_scroll_dir >= 0 {
                                slack / 3
                            } else {
                                (slack * 2) / 3
                            };
                            let max_y0 = layout.total_h.saturating_sub(target_h as u64);
                            (doc_y.saturating_sub(above as u64).min(max_y0), target_h)
                        } else {
                            (doc_y, view_h_px)
                        };

                        let mut pinned: Vec<usize> = Vec::new();
                        let mut burst_degraded = false;
                        for _pass in 0..2 {
                            let vis = layout.visible(strip_y0, strip_h);
                            let candidate_pages: Vec<usize> = vis
                                .filter_map(|si| layout.slots.get(si).map(|slot| slot.page))
                                .collect();
                            if candidate_pages.len() > cache.cap().saturating_sub(1)
                                && strip_h > view_h_px
                            {
                                strip_y0 = doc_y;
                                strip_h = view_h_px;
                                let vis_one = layout.visible(strip_y0, strip_h);
                                pinned = vis_one
                                    .filter_map(|si| layout.slots.get(si).map(|slot| slot.page))
                                    .collect();
                            } else {
                                pinned = candidate_pages;
                            }
                            let mut changed = false;
                            let burst_render = burst_gate.render_allowed(Instant::now());
                            for &page in &pinned {
                                let crop = active_crop(page);
                                let key = render_key(
                                    page,
                                    layout.page_view_w,
                                    view_h_px,
                                    fit_mode,
                                    zoom,
                                    crop,
                                    ink_mode,
                                    theme,
                                    doc_gen,
                                );
                                let size = if let Some(rendered) = cache.peek(&key) {
                                    Some((rendered.width, rendered.height))
                                } else if burst_render {
                                    let rendered = render_page_for_cache(
                                        &doc,
                                        page,
                                        layout.page_view_w,
                                        view_h_px,
                                        crop,
                                        fit_mode,
                                        zoom,
                                        ink_mode,
                                        theme,
                                    );
                                    let size = rendered.as_ref().map(|r| (r.width, r.height));
                                    if let Some(rendered) = rendered {
                                        cache.insert(key, rendered, &pinned);
                                    }
                                    size
                                } else {
                                    burst_degraded = true;
                                    None
                                };
                                if let Some(size) = size
                                    && measured.get(page).copied().flatten() != Some(size)
                                {
                                    if let Some(slot) = measured.get_mut(page) {
                                        *slot = Some(size);
                                    }
                                    changed = true;
                                }
                            }
                            if !changed {
                                break;
                            }
                            let center = layout.center_anchor(doc_y, view_h_px);
                            let old_strip_w = layout.strip_w;
                            layout = rebuild_layout!();
                            doc_y = layout
                                .doc_y_for_center(center, view_h_px)
                                .min(layout.max_scroll_y(view_h_px));
                            scroll_x = StripLayout::preserve_scroll_x(
                                scroll_x,
                                old_strip_w,
                                view_w_px,
                                layout.strip_w,
                                view_w_px,
                            );
                            if strip_h > view_h_px {
                                let total_u32 = layout.total_h.min(u32::MAX as u64) as u32;
                                strip_h = strip_h.min(total_u32).max(view_h_px);
                                let slack = strip_h.saturating_sub(view_h_px);
                                let above = if last_scroll_dir >= 0 {
                                    slack / 3
                                } else {
                                    (slack * 2) / 3
                                };
                                let max_y0 = layout.total_h.saturating_sub(strip_h as u64);
                                strip_y0 = doc_y.saturating_sub(above as u64).min(max_y0);
                            } else {
                                strip_y0 = doc_y;
                            }
                        }
                        for &page in &pinned {
                            let crop = active_crop(page);
                            let key = render_key(
                                page,
                                layout.page_view_w,
                                view_h_px,
                                fit_mode,
                                zoom,
                                crop,
                                ink_mode,
                                theme,
                                doc_gen,
                            );
                            cache.touch(&key);
                        }

                        let mut overlays: Vec<StyledOverlay> = Vec::new();
                        let badge = ((metrics.cell_w * 4) / 5).max(8);
                        let underline_px = underline_px_for(metrics);
                        for &page in &pinned {
                            overlays.extend(page_overlays(
                                page,
                                &store,
                                &agent_stores,
                                badge,
                                underline_px,
                                agent_hidden,
                            ));
                        }
                        for (idx, hit) in search_hits.iter().enumerate() {
                            let page = hit.page_index.max(0) as usize;
                            if !pinned.contains(&page) {
                                continue;
                            }
                            let is_active = idx == active_hit;
                            overlays.push(
                                Overlay {
                                    page,
                                    rect: hit.rect(),
                                    color: if is_active {
                                        Rgb::new(0xf9, 0x73, 0x16)
                                    } else {
                                        Rgb::new(0xfa, 0xcc, 0x15)
                                    },
                                    fill_pct: if is_active { 40 } else { 24 },
                                    border_px: if is_active { 2 } else { 0 },
                                    badge_px: 0,
                                }
                                .into(),
                            );
                        }

                        if let Some(sel) = last_text_sel.as_ref()
                            && sel.doc_gen == doc_gen
                            && pinned.contains(&sel.page)
                        {
                            for rect in &sel.rects {
                                overlays.push(
                                    Overlay {
                                        page: sel.page,
                                        rect: *rect,
                                        color: HighlightColor::Sky.rgb(),
                                        fill_pct: 26,
                                        border_px: 0,
                                        badge_px: 0,
                                    }
                                    .into(),
                                );
                            }
                        }

                        if let Some(state) = &drag
                            && let Some(si) = layout.slot_for_page(state.page)
                        {
                            let slot = layout.slots[si];
                            let sx = layout.strip_x(si);
                            let crop = active_crop(state.page);
                            let to_page = |dx: u32, dy: u64| -> (u32, u32) {
                                let px = dx.saturating_sub(sx).min(slot.w.saturating_sub(1));
                                let py = dy
                                    .saturating_sub(slot.y)
                                    .min(slot.h.saturating_sub(1) as u64);
                                (px, py as u32)
                            };
                            let (ax, ay) = to_page(state.start_doc.0, state.start_doc.1);
                            let (bx, by) = to_page(state.cur_doc.0, state.cur_doc.1);
                            let drag_color = match tool {
                                ToolMode::Snip => {
                                    if ink_mode == InkMode::Paper {
                                        Rgb::new(0x25, 0x63, 0xeb)
                                    } else {
                                        theme.fg
                                    }
                                }
                                ToolMode::Read => HighlightColor::Sky.rgb(),
                                ToolMode::Highlight | ToolMode::Note => color.rgb(),
                            };
                            let selection = match tool {
                                ToolMode::Snip => None,
                                ToolMode::Read | ToolMode::Highlight | ToolMode::Note => {
                                    select_text_between_cropped_pixels(
                                        &doc,
                                        state.page as i32,
                                        crop,
                                        slot.w,
                                        slot.h,
                                        (ax, ay),
                                        (bx, by),
                                    )
                                }
                            };
                            match selection {
                                Some(sel) => {
                                    let fill_pct = match tool {
                                        ToolMode::Highlight => 32,
                                        ToolMode::Read => 26,
                                        ToolMode::Snip | ToolMode::Note => 20,
                                    };
                                    for rect in sel.rects {
                                        overlays.push(
                                            Overlay {
                                                page: state.page,
                                                rect,
                                                color: drag_color,
                                                fill_pct,
                                                border_px: 0,
                                                badge_px: 0,
                                            }
                                            .into(),
                                        );
                                    }
                                }
                                None if tool == ToolMode::Read => {}
                                None => {
                                    overlays.push(
                                        Overlay {
                                            page: state.page,
                                            rect: NormRect::from_cropped_px(
                                                crop,
                                                slot.w,
                                                slot.h,
                                                PixelRect {
                                                    x: ax.min(bx),
                                                    y: ay.min(by),
                                                    w: ax.abs_diff(bx).max(1),
                                                    h: ay.abs_diff(by).max(1),
                                                },
                                            ),
                                            color: drag_color,
                                            fill_pct: 18,
                                            border_px: 3,
                                            badge_px: 0,
                                        }
                                        .into(),
                                    );
                                }
                            }
                        }

                        let active_hints = match &mode {
                            Mode::LinkHints {
                                typed,
                                hints,
                                anchor,
                            } if *anchor == (doc_gen, doc_y, scroll_x, view_w_px, view_h_px) => {
                                Some((typed.to_ascii_lowercase(), hints))
                            }
                            _ => None,
                        };
                        if let Some((typed_lower, hints)) = &active_hints {
                            for hint in hints.iter() {
                                if !hint.label.starts_with(typed_lower.as_str()) {
                                    continue;
                                }
                                overlays.push(
                                    Overlay {
                                        page: hint.page,
                                        rect: hint.rect,
                                        color: hint.class.rgb(),
                                        fill_pct: 18,
                                        border_px: 1,
                                        badge_px: 0,
                                    }
                                    .into(),
                                );
                            }
                        }

                        let colors = strip_colors(theme, ink_mode);
                        let page_px = |page: usize| -> Option<&RenderedPage> {
                            let crop = active_crop(page);
                            cache.peek(&render_key(
                                page,
                                layout.page_view_w,
                                view_h_px,
                                fit_mode,
                                zoom,
                                crop,
                                ink_mode,
                                theme,
                                doc_gen,
                            ))
                        };
                        composite_viewport_styled(
                            &mut view_buf,
                            view_w_px,
                            strip_h,
                            &layout,
                            strip_y0,
                            scroll_x,
                            &page_px,
                            &active_crop,
                            colors,
                            &overlays,
                        );

                        if let Some((typed_lower, hints)) = &active_hints {
                            let scale = hints::hint_scale(metrics.cell_h);
                            let typed_len = typed_lower.len();
                            let y_off = layout.y_offset(view_h_px) as i64;
                            for hint in hints.iter() {
                                if !hint.label.starts_with(typed_lower.as_str()) {
                                    continue;
                                }
                                let Some(slot_idx) = layout.slot_for_page(hint.page) else {
                                    continue;
                                };
                                let slot = layout.slots[slot_idx];
                                let (rx0, ry0, _, _) =
                                    hint.rect
                                        .to_cropped_px(active_crop(hint.page), slot.w, slot.h);
                                let (label_w, label_h) = hints::label_px_size(&hint.label, scale);
                                let x = (layout.strip_x(slot_idx) as i64 - scroll_x as i64 + rx0)
                                    .clamp(0, view_w_px.saturating_sub(label_w) as i64);
                                let y = (slot.y as i64 - strip_y0 as i64 + ry0 + y_off
                                    - label_h as i64)
                                    .clamp(0, view_h_px.saturating_sub(label_h) as i64);
                                hints::paint_hint(
                                    &mut view_buf,
                                    view_w_px,
                                    strip_h,
                                    &hints::HintPaint {
                                        x,
                                        y,
                                        label: &hint.label,
                                        fill: hint.class.rgb(),
                                        ink: Rgb::new(0x0b, 0x0b, 0x0f),
                                        scale,
                                        dim_prefix: typed_len,
                                    },
                                );
                            }
                        }

                        if need_clear {
                            execute!(out, MoveTo(0, 0), Clear(ClearType::All))?;
                            need_clear = false;
                        }
                        let id = next_id;
                        next_id = next_id.wrapping_add(1).max(1);
                        let src_y = doc_y
                            .saturating_sub(strip_y0)
                            .min(strip_h.saturating_sub(view_h_px) as u64)
                            as u32;
                        presenter.transmit_rgba(&mut out, id, &view_buf, view_w_px, strip_h)?;
                        KittyPresenter::place_crop(
                            &mut out,
                            id,
                            1,
                            0,
                            src_y,
                            view_w_px,
                            view_h_px,
                            rail_cols,
                            0,
                            canvas_cols,
                            canvas_rows,
                        )?;
                        if let Some(prev) = shown_id
                            && prev != id
                        {
                            delete_image(&mut out, prev)?;
                        }
                        shown_id = Some(id);
                        let final_sig = compute_strip_sig(
                            fit_mode,
                            crop_enabled,
                            ink_mode,
                            zoom_milli,
                            theme,
                            view_mode,
                            single_page,
                            rail_cols,
                            layout.total_h,
                            agent_hidden,
                            &search_query,
                            active_hit,
                            search_hits.len(),
                            &store,
                            &agent_stores,
                            drag.is_some(),
                            link_hints_sig,
                            effective_spread == SpreadMode::Dual,
                            layout.page_view_w,
                            text_selection_sig(last_text_sel.as_ref()),
                        );
                        gpu_strip = if drag.is_none() && !is_link_hints && !burst_degraded {
                            Some(GpuStrip {
                                image_id: id,
                                y0: strip_y0,
                                height: strip_h,
                                width: view_w_px,
                                scroll_x,
                                doc_gen,
                                content_sig: final_sig,
                            })
                        } else {
                            None
                        };
                        transport_tag = presenter.transport().short_label();
                    }
                    let now_frame = Instant::now();
                    let frame_ms = frame_t0.elapsed().as_millis().min(9999) as u16;
                    frame_instants.push_back(now_frame);
                    while frame_instants
                        .front()
                        .is_some_and(|t| now_frame.duration_since(*t) > Duration::from_secs(1))
                    {
                        frame_instants.pop_front();
                    }

                    let page_1 = layout.center_page(doc_y, view_h_px) as i32 + 1;
                    let search_badge = if search_query.is_empty() || search_hits.is_empty() {
                        None
                    } else {
                        Some((
                            search_query.as_str(),
                            (active_hit + 1).min(search_hits.len()),
                            search_hits.len(),
                        ))
                    };
                    let (prompt_label, prompt_text) = match &mode {
                        Mode::SearchInput { query } => ("find", query.as_str()),
                        Mode::NoteInput { target, text } => (
                            match target {
                                NoteTarget::Edit { .. } => "edit note",
                                NoteTarget::New { .. } => "note",
                            },
                            text.as_str(),
                        ),
                        _ => ("", ""),
                    };
                    let mut link_prompt = String::new();
                    let prompt = match &mode {
                        Mode::SearchInput { .. } | Mode::NoteInput { .. } => {
                            Some((prompt_label, prompt_text))
                        }
                        Mode::LinkHints { typed, .. } => {
                            if typed.is_empty() {
                                link_prompt.push_str("a-z open · A-Z bg · Esc cancel");
                            } else {
                                link_prompt.push_str(typed);
                                link_prompt.push_str(" · a-z open · A-Z bg · Esc cancel");
                            }
                            Some(("link", link_prompt.as_str()))
                        }
                        _ => None,
                    };
                    let message = toast.as_ref().map(|(msg, _)| msg.as_str());
                    let status = StatusModel {
                        title: &title,
                        page_1,
                        total: total_pages,
                        zoom_pct: (zoom * 100.0).round() as u32,
                        fit: fit_mode,
                        crop_on: crop_enabled,
                        ink: ink_mode,
                        view: view_mode,
                        tool,
                        color,
                        search: search_badge,
                        message,
                        prompt,
                    };
                    if rail_cols > 0 {
                        let center_page = layout.center_page(doc_y, view_h_px);
                        let rail_sig = (
                            active_idx,
                            center_page,
                            rail_focused,
                            rail_selected_doc,
                            rail_cols,
                        );
                        if gpu_hit.is_none() || last_rail_sig != Some(rail_sig) {
                            let docs: Vec<RailDocItem> = sessions
                                .iter()
                                .enumerate()
                                .map(|(idx, session)| {
                                    let notes = if idx == active_idx {
                                        store.items.len()
                                            + agent_stores
                                                .iter()
                                                .map(|(_, layer)| layer.items.len())
                                                .sum::<usize>()
                                    } else {
                                        session.note_count()
                                    };
                                    let page = if idx == active_idx {
                                        single_page
                                    } else {
                                        session.single_page
                                    };
                                    let total = session.total_pages.max(1) as usize;
                                    RailDocItem {
                                        title: session.title(),
                                        progress: format!("{}/{}", (page + 1).min(total), total),
                                        badge: if notes > 0 {
                                            format!("{notes}n")
                                        } else {
                                            String::new()
                                        },
                                        active: idx == active_idx,
                                        unseen: session.unseen_by.is_some(),
                                    }
                                })
                                .collect();
                            let outline_items: Vec<RailOutlineItem> = {
                                let entries = filtered_outline(&outline, "");
                                let active_pos = entries.iter().rposition(|entry| {
                                    entry.page_index.max(0) as usize <= center_page
                                });
                                entries
                                    .iter()
                                    .enumerate()
                                    .map(|(pos, entry)| RailOutlineItem {
                                        title: entry.title.clone(),
                                        depth: entry.depth,
                                        active: Some(pos) == active_pos,
                                    })
                                    .collect()
                            };
                            draw_rail(
                                &mut out,
                                metrics,
                                theme,
                                rail_cols,
                                &stack_name,
                                &docs,
                                &outline_items,
                                rail_focused,
                                rail_selected_doc,
                            )?;
                            last_rail_sig = Some(rail_sig);
                        }
                    } else {
                        last_rail_sig = None;
                    }
                    let any_unseen = sessions.iter().any(|session| session.unseen_by.is_some());
                    let perf = perf_hud.then(|| {
                        (
                            frame_instants.len().min(999) as u16,
                            frame_ms,
                            transport_tag,
                        )
                    });
                    draw_status_bar_ex(
                        &mut out,
                        metrics,
                        &status,
                        StatusExtras {
                            doc_pos: Some((active_idx + 1, sessions.len(), any_unseen)),
                            agent_hidden,
                            rail_pinned,
                            perf,
                            spread: effective_spread == SpreadMode::Dual,
                            fetching: fetch_worker.in_flight_len(),
                        },
                        theme,
                    )?;
                    out.write_all(b"\x1b[?2026l")?;
                    out.flush()?;
                    need_draw = false;
                }

                // Off-thread GPU strip pre-staging: when pages for the next strip are already
                // in PageCache, dispatch composite + file/shm write to `strip_worker` immediately
                // even mid-fling (0 ms UI stall). Only PDFium rendering waits for >=100 ms idle.
                let is_idle = !need_draw
                    && smooth_target.is_none()
                    && burst_gate.render_allowed(Instant::now())
                    && last_input_at.elapsed() >= Duration::from_millis(100)
                    && !event::poll(Duration::ZERO)?;
                let mut prefetched_page = false;
                if is_idle {
                    let vis_now = layout.visible(doc_y, view_h_px);
                    let pinned_now: Vec<usize> = vis_now
                        .filter_map(|slot_idx| layout.slots.get(slot_idx).map(|s| s.page))
                        .collect();
                    if pinned_now.len() < cache.cap() {
                        let center = layout.center_page(doc_y, view_h_px);
                        let candidates: [Option<usize>; 2] = if last_scroll_dir >= 0 {
                            [center.checked_add(1), center.checked_sub(1)]
                        } else {
                            [center.checked_sub(1), center.checked_add(1)]
                        };
                        for candidate in candidates.into_iter().flatten() {
                            if candidate >= total_pages as usize {
                                continue;
                            }
                            let crop = active_crop(candidate);
                            let key = render_key(
                                candidate,
                                layout.page_view_w,
                                view_h_px,
                                fit_mode,
                                zoom,
                                crop,
                                ink_mode,
                                theme,
                                doc_gen,
                            );
                            if cache.contains(&key) {
                                continue;
                            }
                            if let Some(rendered) = render_page_for_cache(
                                &doc,
                                candidate,
                                layout.page_view_w,
                                view_h_px,
                                crop,
                                fit_mode,
                                zoom,
                                ink_mode,
                                theme,
                            ) && cache
                                .can_insert_without_evicting(rendered.rgba.len(), &pinned_now)
                            {
                                cache.insert(key, rendered, &pinned_now);
                                prefetched_page = true;
                            }
                            break;
                        }
                    }
                }

                if !need_draw
                    && !prefetched_page
                    && !strip_worker.is_busy()
                    && drag.is_none()
                    && view_mode == ViewMode::Continuous
                    && presenter.transport() != KittyTransport::Direct
                    && layout.total_h > view_h_px as u64
                    && let Some(cur) = gpu_strip.as_ref()
                    && shown_id == Some(cur.image_id)
                    && cur.doc_gen == doc_gen
                    && cur.width == view_w_px
                    && cur.scroll_x == scroll_x
                {
                    let cur_end = cur.y0.saturating_add(cur.height as u64);
                    let view_end = doc_y.saturating_add(view_h_px as u64);
                    let max_by_mem = ((32 * 1024 * 1024) / (view_w_px.max(1) * 4)).max(view_h_px);
                    let total_u32 = layout.total_h.min(u32::MAX as u64) as u32;
                    let next_h = view_h_px
                        .saturating_mul(3)
                        .min(max_by_mem)
                        .min(total_u32)
                        .max(view_h_px);
                    let (want_prestage, raw_next_y0) = if last_scroll_dir >= 0 {
                        let rem = cur_end.saturating_sub(view_end);
                        let more_below = cur_end < layout.total_h;
                        let target_y0 = cur_end.saturating_sub(view_h_px as u64);
                        (
                            more_below && rem <= (view_h_px as u64).saturating_mul(2),
                            target_y0,
                        )
                    } else {
                        let rem = doc_y.saturating_sub(cur.y0);
                        let more_above = cur.y0 > 0;
                        let target_y0 = cur
                            .y0
                            .saturating_add(view_h_px as u64)
                            .saturating_sub(next_h as u64);
                        (
                            more_above && rem <= (view_h_px as u64).saturating_mul(2),
                            target_y0,
                        )
                    };
                    let next_y0 = raw_next_y0.min(layout.total_h.saturating_sub(next_h as u64));
                    let already_staged = next_gpu_strip.as_ref().is_some_and(|n| {
                        n.doc_gen == cur.doc_gen
                            && n.content_sig == cur.content_sig
                            && n.width == cur.width
                            && n.scroll_x == cur.scroll_x
                            && n.y0 == next_y0
                            && n.height == next_h
                    });
                    if want_prestage && !already_staged {
                        let next_pages: Vec<usize> = layout
                            .visible(next_y0, next_h)
                            .filter_map(|si| layout.slots.get(si).map(|slot| slot.page))
                            .collect();
                        if next_pages.len() <= cache.cap().saturating_sub(1) {
                            let mut job_pages = Vec::with_capacity(next_pages.len());
                            let mut missing_page: Option<usize> = None;
                            for &page in &next_pages {
                                let crop = active_crop(page);
                                let key = render_key(
                                    page,
                                    layout.page_view_w,
                                    view_h_px,
                                    fit_mode,
                                    zoom,
                                    crop,
                                    ink_mode,
                                    theme,
                                    doc_gen,
                                );
                                if let Some(arc) = cache.peek_arc(&key) {
                                    job_pages.push((page, arc, crop));
                                } else {
                                    missing_page = Some(page);
                                    break;
                                }
                            }
                            if let Some(page) = missing_page {
                                if is_idle {
                                    let pinned_now: Vec<usize> = layout
                                        .visible(doc_y, view_h_px)
                                        .filter_map(|si| layout.slots.get(si).map(|s| s.page))
                                        .collect();
                                    let crop = active_crop(page);
                                    let key = render_key(
                                        page,
                                        layout.page_view_w,
                                        view_h_px,
                                        fit_mode,
                                        zoom,
                                        crop,
                                        ink_mode,
                                        theme,
                                        doc_gen,
                                    );
                                    if let Some(rendered) = render_page_for_cache(
                                        &doc,
                                        page,
                                        layout.page_view_w,
                                        view_h_px,
                                        crop,
                                        fit_mode,
                                        zoom,
                                        ink_mode,
                                        theme,
                                    ) {
                                        cache.insert(key, rendered, &pinned_now);
                                    }
                                }
                            } else {
                                let mut next_overlays: Vec<StyledOverlay> = Vec::new();
                                let badge = ((metrics.cell_w * 4) / 5).max(8);
                                let underline_px = underline_px_for(metrics);
                                for &page in &next_pages {
                                    next_overlays.extend(page_overlays(
                                        page,
                                        &store,
                                        &agent_stores,
                                        badge,
                                        underline_px,
                                        agent_hidden,
                                    ));
                                }
                                for (idx, hit) in search_hits.iter().enumerate() {
                                    let page = hit.page_index.max(0) as usize;
                                    if !next_pages.contains(&page) {
                                        continue;
                                    }
                                    let is_active = idx == active_hit;
                                    next_overlays.push(
                                        Overlay {
                                            page,
                                            rect: hit.rect(),
                                            color: if is_active {
                                                Rgb::new(0xf9, 0x73, 0x16)
                                            } else {
                                                Rgb::new(0xfa, 0xcc, 0x15)
                                            },
                                            fill_pct: if is_active { 40 } else { 24 },
                                            border_px: if is_active { 2 } else { 0 },
                                            badge_px: 0,
                                        }
                                        .into(),
                                    );
                                }
                                if let Some(sel) = last_text_sel.as_ref()
                                    && sel.doc_gen == doc_gen
                                    && next_pages.contains(&sel.page)
                                {
                                    for rect in &sel.rects {
                                        next_overlays.push(
                                            Overlay {
                                                page: sel.page,
                                                rect: *rect,
                                                color: HighlightColor::Sky.rgb(),
                                                fill_pct: 26,
                                                border_px: 0,
                                                badge_px: 0,
                                            }
                                            .into(),
                                        );
                                    }
                                }
                                let id = next_id;
                                next_id = next_id.wrapping_add(1).max(1);
                                let seq = presenter.alloc_seq();
                                let job = StripJob {
                                    strip: GpuStrip {
                                        image_id: id,
                                        y0: next_y0,
                                        height: next_h,
                                        width: view_w_px,
                                        scroll_x,
                                        doc_gen,
                                        content_sig: cur.content_sig,
                                    },
                                    seq,
                                    transport: presenter.transport(),
                                    layout: layout.clone(),
                                    pages: job_pages,
                                    colors: strip_colors(theme, ink_mode),
                                    overlays: next_overlays,
                                };
                                strip_worker.submit(job);
                            }
                        }
                    }
                }

                // Quietly hydrate one unloaded multi-doc placeholder per idle tick (nearest
                // neighbors first) so cold boot stays ~300 ms while subsequent `L`/`H` switches
                // hit warm metadata immediately.
                if is_idle
                    && !prefetched_page
                    && !strip_worker.is_busy()
                    && sessions.len() > 1
                    && !event::poll(Duration::ZERO)?
                {
                    let len = sessions.len();
                    let mut candidate: Option<usize> = None;
                    for dist in 1..len {
                        let fwd = (active_idx + dist) % len;
                        if !sessions[fwd].loaded {
                            candidate = Some(fwd);
                            break;
                        }
                        let bwd = (active_idx + len - dist) % len;
                        if !sessions[bwd].loaded {
                            candidate = Some(bwd);
                            break;
                        }
                    }
                    if let Some(idx) = candidate {
                        let _ = sessions[idx].ensure_loaded(
                            &engine,
                            password.as_deref(),
                            annot_dir.as_deref(),
                            view_w_px,
                            view_h_px,
                            metrics,
                        );
                    }
                }
            }
        }

        let idle_wait = if need_draw {
            Duration::ZERO
        } else if smooth_target.is_some() {
            Duration::from_millis(1)
        } else if strip_worker.is_busy() {
            Duration::from_millis(8)
        } else if last_input_at.elapsed() < Duration::from_millis(120) {
            Duration::from_millis(16)
        } else {
            Duration::from_millis(50)
        };
        let idle_wait = if fetch_worker.in_flight_len() > 0 {
            idle_wait.min(Duration::from_millis(50))
        } else {
            idle_wait
        };
        let idle_wait = match burst_gate.wake_in(Instant::now()) {
            Some(wake) => idle_wait.min(wake),
            None => idle_wait,
        };
        macro_rules! reset_burst {
            () => {{
                if burst_gate.wake_in(Instant::now()).is_some() {
                    need_draw = true;
                }
                burst_gate.reset();
            }};
        }
        let mut processed = 0;
        while processed < 64
            && event::poll(if processed == 0 {
                idle_wait
            } else {
                Duration::ZERO
            })?
        {
            processed += 1;
            let ev = event::read()?;
            if matches!(ev, Event::Key(_) | Event::Mouse(_) | Event::Paste(_)) {
                last_input_at = Instant::now();
            }
            match ev {
                Event::Key(key)
                    if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) =>
                {
                    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
                    drag = None;
                    let mut next_mode: Option<Mode> = None;
                    let mut nav_key_handled = false;
                    match &mut mode {
                        Mode::SearchInput { query } => match key.code {
                            KeyCode::Esc => {
                                next_mode = Some(Mode::Reading);
                            }
                            KeyCode::Enter => {
                                search_query = query.trim().to_string();
                                search_hits = search_document(&doc, &search_query);
                                let cur_page = layout.center_page(doc_y, view_h_px) as i32;
                                active_hit = search_hits
                                    .iter()
                                    .position(|h| h.page_index >= cur_page)
                                    .unwrap_or(0);
                                if search_hits.is_empty() {
                                    toast = Some((
                                        "no matches".to_string(),
                                        Instant::now() + Duration::from_secs(2),
                                    ));
                                } else {
                                    jump_to_location!(
                                        search_hits[active_hit].page_index.max(0) as usize,
                                        search_hits[active_hit].norm_y0
                                    );
                                }
                                next_mode = Some(Mode::Reading);
                                need_draw = true;
                            }
                            KeyCode::Backspace => {
                                query.pop();
                                need_draw = true;
                            }
                            KeyCode::Char(ch) if !ctrl => {
                                push_input(query, &ch.to_string(), 200);
                                need_draw = true;
                            }
                            _ => {}
                        },
                        Mode::NoteInput { target, text } => match key.code {
                            KeyCode::Esc => {
                                next_mode = Some(Mode::Reading);
                            }
                            KeyCode::Enter => {
                                let body = annotations::clean_note(text);
                                let mut saved = false;
                                let mut cancelled = false;
                                let mut failure: Option<String> = None;
                                match target {
                                    NoteTarget::New {
                                        doc_key,
                                        page,
                                        rect,
                                        rects,
                                        quote,
                                    } => {
                                        if body.is_empty() {
                                            cancelled = true;
                                        } else {
                                            match annot_dir.as_deref() {
                                                Some(dir) => match annotations::transact_layer(
                                                    dir,
                                                    doc_key,
                                                    HUMAN_LAYER,
                                                    |disk| {
                                                        disk.add_with_rects(
                                                            *page,
                                                            AnnotKind::Note,
                                                            color,
                                                            *rect,
                                                            rects.clone(),
                                                            quote,
                                                            &body,
                                                            now_ms(),
                                                        );
                                                        Ok(())
                                                    },
                                                ) {
                                                    Ok(((), committed)) => {
                                                        adopt_commit!(
                                                            doc_key.clone(),
                                                            HUMAN_LAYER,
                                                            committed
                                                        );
                                                        saved = true;
                                                    }
                                                    Err(err) => {
                                                        failure =
                                                            Some(format!("save failed: {err:#}"));
                                                    }
                                                },
                                                None => {
                                                    failure = Some(
                                                        "annotations directory unavailable"
                                                            .to_string(),
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    NoteTarget::Edit { doc_key, id } => {
                                        let template =
                                            layer_lookup(HUMAN_LAYER, &store, &agent_stores, *id);
                                        match save_note_in_layer(
                                            annot_dir.as_deref(),
                                            doc_key,
                                            *id,
                                            &body,
                                            template.as_ref(),
                                        ) {
                                            Ok(committed) => {
                                                adopt_commit!(
                                                    doc_key.clone(),
                                                    HUMAN_LAYER,
                                                    committed
                                                );
                                                saved = true;
                                            }
                                            Err(err) => {
                                                failure = Some(format!("save failed: {err:#}"));
                                            }
                                        }
                                    }
                                }
                                if saved {
                                    toast = Some((
                                        "note saved".to_string(),
                                        Instant::now() + Duration::from_secs(2),
                                    ));
                                    next_mode = Some(Mode::Reading);
                                } else if cancelled {
                                    toast = Some((
                                        "note cancelled".to_string(),
                                        Instant::now() + Duration::from_secs(2),
                                    ));
                                    next_mode = Some(Mode::Reading);
                                } else if let Some(msg) = failure {
                                    toast = Some((msg, Instant::now() + Duration::from_secs(4)));
                                }
                                need_draw = true;
                            }
                            KeyCode::Backspace => {
                                text.pop();
                                need_draw = true;
                            }
                            KeyCode::Char(ch) if !ctrl => {
                                push_input(text, &ch.to_string(), 4000);
                                need_draw = true;
                            }
                            _ => {}
                        },
                        Mode::Outline { filter, selected } => match key.code {
                            KeyCode::Esc => {
                                next_mode = Some(Mode::Reading);
                            }
                            KeyCode::Enter => {
                                let matches = filtered_outline(&outline, filter);
                                if let Some(entry) =
                                    matches.get((*selected).min(matches.len().saturating_sub(1)))
                                {
                                    let page = entry.page_index.max(0) as usize;
                                    jump_to_location!(page, 0.0f32);
                                }
                                next_mode = Some(Mode::Reading);
                                need_draw = true;
                            }
                            KeyCode::Down => {
                                let len = filtered_outline(&outline, filter).len();
                                if len > 0 {
                                    *selected = (*selected + 1).min(len - 1);
                                }
                                need_draw = true;
                            }
                            KeyCode::Up => {
                                *selected = selected.saturating_sub(1);
                                need_draw = true;
                            }
                            KeyCode::Backspace => {
                                filter.pop();
                                *selected = 0;
                                need_draw = true;
                            }
                            KeyCode::Char(ch) if !ctrl => {
                                push_input(filter, &ch.to_string(), 80);
                                *selected = 0;
                                need_draw = true;
                            }
                            _ => {}
                        },
                        Mode::Help { scroll } => match key.code {
                            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('?') => {
                                next_mode = Some(Mode::Reading);
                            }
                            KeyCode::Down | KeyCode::Char('j') | KeyCode::Char(' ') => {
                                *scroll = scroll.saturating_add(1).min(help_max_scroll(metrics));
                                need_draw = true;
                            }
                            KeyCode::Up | KeyCode::Char('k') => {
                                *scroll = scroll.saturating_sub(1);
                                need_draw = true;
                            }
                            KeyCode::Char('g') | KeyCode::Home => {
                                *scroll = 0;
                                need_draw = true;
                            }
                            KeyCode::Char('G') | KeyCode::End => {
                                *scroll = help_max_scroll(metrics);
                                need_draw = true;
                            }
                            _ => {}
                        },
                        Mode::Annotations {
                            filter,
                            filtering,
                            selected,
                            author_filter,
                            confirm_delete,
                        } => {
                            if *filtering {
                                match key.code {
                                    KeyCode::Esc => {
                                        filter.clear();
                                        *filtering = false;
                                        *selected = 0;
                                        need_draw = true;
                                    }
                                    KeyCode::Enter => {
                                        *filtering = false;
                                        *selected = 0;
                                        need_draw = true;
                                    }
                                    KeyCode::Backspace => {
                                        filter.pop();
                                        *selected = 0;
                                        need_draw = true;
                                    }
                                    KeyCode::Char(ch) if !ctrl => {
                                        push_input(filter, &ch.to_string(), 80);
                                        *selected = 0;
                                        need_draw = true;
                                    }
                                    _ => {}
                                }
                            } else {
                                let entries =
                                    drawer_entries(&store, &agent_stores, filter, *author_filter);
                                let count = entries.len();
                                let current = entries
                                    .get((*selected).min(count.saturating_sub(1)))
                                    .cloned();
                                match key.code {
                                    KeyCode::Esc | KeyCode::Char('t') | KeyCode::Char('q') => {
                                        next_mode = Some(Mode::Reading);
                                    }
                                    KeyCode::Char('a') => {
                                        *author_filter = author_filter.next();
                                        *selected = 0;
                                        *confirm_delete = None;
                                        need_draw = true;
                                    }
                                    KeyCode::Char('/') => {
                                        *filtering = true;
                                        *confirm_delete = None;
                                        need_draw = true;
                                    }
                                    KeyCode::Down | KeyCode::Char('j') => {
                                        if count > 0 {
                                            *selected = (*selected + 1).min(count - 1);
                                        }
                                        *confirm_delete = None;
                                        need_draw = true;
                                    }
                                    KeyCode::Char('k') | KeyCode::Up => {
                                        let agent_row = current
                                            .as_ref()
                                            .filter(|(layer, _)| layer != HUMAN_LAYER)
                                            .map(|(layer, annot)| (layer.clone(), annot.id));
                                        if let (KeyCode::Char('k'), Some((layer, id))) =
                                            (key.code, agent_row)
                                        {
                                            match promote_agent(
                                                annot_dir.as_deref(),
                                                &annot_key,
                                                &layer,
                                                id,
                                            ) {
                                                Ok(_) => {
                                                    reload_layers_local!();
                                                    toast = Some((
                                                        "kept in your annotations".to_string(),
                                                        Instant::now() + Duration::from_secs(2),
                                                    ));
                                                }
                                                Err(err) => {
                                                    toast = Some((
                                                        format!("keep failed: {err:#}"),
                                                        Instant::now() + Duration::from_secs(4),
                                                    ));
                                                }
                                            }
                                        } else {
                                            *selected = selected.saturating_sub(1);
                                        }
                                        *confirm_delete = None;
                                        need_draw = true;
                                    }
                                    KeyCode::Char('g') => {
                                        *selected = 0;
                                        *confirm_delete = None;
                                        need_draw = true;
                                    }
                                    KeyCode::Char('G') => {
                                        *selected = count.saturating_sub(1);
                                        *confirm_delete = None;
                                        need_draw = true;
                                    }
                                    KeyCode::Enter => {
                                        if let Some((_, annot)) = current.clone() {
                                            jump_to_location!(
                                                annot.page.max(0) as usize,
                                                annot.rect[1]
                                            );
                                        }
                                        next_mode = Some(Mode::Reading);
                                        need_draw = true;
                                    }
                                    KeyCode::Char('e') => {
                                        if let Some((layer, annot)) = current.clone() {
                                            let promoted = if layer == HUMAN_LAYER {
                                                Ok(annot.id)
                                            } else {
                                                promote_agent(
                                                    annot_dir.as_deref(),
                                                    &annot_key,
                                                    &layer,
                                                    annot.id,
                                                )
                                            };
                                            match promoted {
                                                Ok(id) => {
                                                    if layer != HUMAN_LAYER {
                                                        reload_layers_local!();
                                                    }
                                                    next_mode = Some(Mode::NoteInput {
                                                        target: NoteTarget::Edit {
                                                            doc_key: annot_key.clone(),
                                                            id,
                                                        },
                                                        text: annot.note.clone(),
                                                    });
                                                    need_clear = true;
                                                    need_draw = true;
                                                }
                                                Err(err) => {
                                                    toast = Some((
                                                        format!("edit failed: {err:#}"),
                                                        Instant::now() + Duration::from_secs(4),
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                    KeyCode::Char('d') => {
                                        if let Some((layer, annot)) = current.clone() {
                                            if store.read_only {
                                                toast = Some((
                                                    "annotations are read-only".to_string(),
                                                    Instant::now() + Duration::from_secs(3),
                                                ));
                                                *confirm_delete = None;
                                            } else if *confirm_delete
                                                == Some((layer.clone(), annot.id))
                                            {
                                                match delete_in_layer(
                                                    annot_dir.as_deref(),
                                                    &annot_key,
                                                    &layer,
                                                    annot.id,
                                                ) {
                                                    Ok((removed, committed)) => {
                                                        adopt_commit!(
                                                            annot_key.clone(),
                                                            &layer,
                                                            committed
                                                        );
                                                        match removed {
                                                            Some(removed) => {
                                                                if layer == HUMAN_LAYER {
                                                                    undo_annot = Some(UndoEntry {
                                                                        doc_key: annot_key.clone(),
                                                                        layer: layer.clone(),
                                                                        annot: removed,
                                                                    });
                                                                }
                                                                toast = Some((
                                                                    "deleted (press u to undo)"
                                                                        .to_string(),
                                                                    Instant::now()
                                                                        + Duration::from_secs(4),
                                                                ));
                                                            }
                                                            None => {
                                                                toast = Some((
                                                                    "annotation was already gone"
                                                                        .to_string(),
                                                                    Instant::now()
                                                                        + Duration::from_secs(3),
                                                                ));
                                                            }
                                                        }
                                                    }
                                                    Err(err) => {
                                                        toast = Some((
                                                            format!("delete failed: {err:#}"),
                                                            Instant::now() + Duration::from_secs(4),
                                                        ));
                                                    }
                                                }
                                                *confirm_delete = None;
                                                let remaining = drawer_entries(
                                                    &store,
                                                    &agent_stores,
                                                    filter,
                                                    *author_filter,
                                                )
                                                .len();
                                                *selected =
                                                    (*selected).min(remaining.saturating_sub(1));
                                            } else {
                                                *confirm_delete = Some((layer, annot.id));
                                            }
                                            need_draw = true;
                                        }
                                    }
                                    KeyCode::Char('u') => {
                                        if let Some(UndoEntry {
                                            doc_key,
                                            layer,
                                            annot,
                                        }) = undo_annot.take()
                                        {
                                            match restore_in_layer(
                                                annot_dir.as_deref(),
                                                &doc_key,
                                                &layer,
                                                annot,
                                            ) {
                                                Ok(committed) => {
                                                    adopt_commit!(
                                                        doc_key.clone(),
                                                        &layer,
                                                        committed
                                                    );
                                                    toast = Some((
                                                        "restored".to_string(),
                                                        Instant::now() + Duration::from_secs(2),
                                                    ));
                                                }
                                                Err(err) => {
                                                    toast = Some((
                                                        format!("restore failed: {err:#}"),
                                                        Instant::now() + Duration::from_secs(4),
                                                    ));
                                                }
                                            }
                                        }
                                        need_draw = true;
                                    }
                                    KeyCode::Char('y') => {
                                        let created_ymd = annotations::utc_ymd(now_ms());
                                        let markdown = annotations::to_obsidian_markdown(
                                            &annotations::ExportMeta {
                                                title: &title,
                                                state_key: &annot_key,
                                                created_ymd: &created_ymd,
                                            },
                                            &store,
                                            &agent_stores,
                                            &annotations::ExportOptions {
                                                obsidian: true,
                                                include_agent: true,
                                            },
                                        );
                                        match annot_dir.as_deref() {
                                            Some(dir) => {
                                                let export_path = annotations::markdown_export_path(
                                                    dir, &annot_key,
                                                );
                                                match crate::paths::ensure_private_dir(dir)
                                                    .and_then(|()| {
                                                        crate::paths::write_private_file(
                                                            &export_path,
                                                            markdown.as_bytes(),
                                                            true,
                                                        )
                                                    }) {
                                                    Ok(path) => {
                                                        let mut out = io::stdout();
                                                        if markdown.len()
                                                            <= annotations::MAX_CLIPBOARD_MD_BYTES
                                                        {
                                                            let _ = copy_to_clipboard(
                                                                &mut out, &markdown,
                                                            );
                                                        } else {
                                                            let _ = copy_to_clipboard(
                                                                &mut out,
                                                                &path.display().to_string(),
                                                            );
                                                        }
                                                        toast = Some((
                                                            format!(
                                                                "exported {} (copied)",
                                                                path.display()
                                                            ),
                                                            Instant::now() + Duration::from_secs(4),
                                                        ));
                                                    }
                                                    Err(err) => {
                                                        toast = Some((
                                                            format!("export failed: {err:#}"),
                                                            Instant::now() + Duration::from_secs(4),
                                                        ));
                                                    }
                                                }
                                            }
                                            None => {
                                                toast = Some((
                                                    "annotations directory unavailable".to_string(),
                                                    Instant::now() + Duration::from_secs(4),
                                                ));
                                            }
                                        }
                                        need_draw = true;
                                    }
                                    _ => {}
                                }
                                if !matches!(key.code, KeyCode::Char('d')) {
                                    *confirm_delete = None;
                                }
                            }
                        }
                        Mode::AnnotView { doc_key, layer, id } => {
                            let doc_key = doc_key.clone();
                            let layer = layer.clone();
                            let id = *id;
                            let active = doc_key == annot_key;
                            let current = if active {
                                layer_lookup(&layer, &store, &agent_stores, id)
                            } else {
                                sessions
                                    .iter()
                                    .find(|session| session.source.state_key == doc_key)
                                    .and_then(|session| {
                                        layer_lookup(
                                            &layer,
                                            &session.human_store,
                                            &session.agent_stores,
                                            id,
                                        )
                                    })
                            };
                            macro_rules! refresh_doc {
                                () => {{
                                    if active {
                                        reload_layers_local!();
                                    } else if let Some(dir) = annot_dir.as_deref()
                                        && let Some(index) = sessions
                                            .iter()
                                            .position(|s| s.source.state_key == doc_key)
                                    {
                                        sessions[index].reload_layers_from_disk(dir);
                                    }
                                }};
                            }
                            match key.code {
                                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => {
                                    next_mode = Some(Mode::Reading);
                                    need_clear = true;
                                    need_draw = true;
                                }
                                KeyCode::Char('k') if layer != HUMAN_LAYER => {
                                    match promote_agent(annot_dir.as_deref(), &doc_key, &layer, id)
                                    {
                                        Ok(_) => {
                                            refresh_doc!();
                                            toast = Some((
                                                "kept in your annotations".to_string(),
                                                Instant::now() + Duration::from_secs(2),
                                            ));
                                        }
                                        Err(err) => {
                                            toast = Some((
                                                format!("keep failed: {err:#}"),
                                                Instant::now() + Duration::from_secs(4),
                                            ));
                                        }
                                    }
                                    next_mode = Some(Mode::Reading);
                                    need_clear = true;
                                    need_draw = true;
                                }
                                KeyCode::Char('e') => {
                                    if active && store.read_only {
                                        toast = Some((
                                            "annotations are read-only".to_string(),
                                            Instant::now() + Duration::from_secs(3),
                                        ));
                                        next_mode = Some(Mode::Reading);
                                        need_clear = true;
                                        need_draw = true;
                                    } else if let Some(annot) = current.clone() {
                                        let promoted = if layer == HUMAN_LAYER {
                                            Ok(id)
                                        } else {
                                            promote_agent(
                                                annot_dir.as_deref(),
                                                &doc_key,
                                                &layer,
                                                id,
                                            )
                                        };
                                        match promoted {
                                            Ok(new_id) => {
                                                if layer != HUMAN_LAYER {
                                                    refresh_doc!();
                                                }
                                                next_mode = Some(Mode::NoteInput {
                                                    target: NoteTarget::Edit {
                                                        doc_key: doc_key.clone(),
                                                        id: new_id,
                                                    },
                                                    text: annot.note.clone(),
                                                });
                                            }
                                            Err(err) => {
                                                toast = Some((
                                                    format!("edit failed: {err:#}"),
                                                    Instant::now() + Duration::from_secs(4),
                                                ));
                                            }
                                        }
                                        need_clear = true;
                                        need_draw = true;
                                    }
                                }
                                KeyCode::Char('d') | KeyCode::Backspace | KeyCode::Delete => {
                                    if active && store.read_only {
                                        toast = Some((
                                            "annotations are read-only".to_string(),
                                            Instant::now() + Duration::from_secs(3),
                                        ));
                                    } else {
                                        match delete_in_layer(
                                            annot_dir.as_deref(),
                                            &doc_key,
                                            &layer,
                                            id,
                                        ) {
                                            Ok((removed, committed)) => {
                                                refresh_doc!();
                                                let _ = committed;
                                                match removed {
                                                    Some(removed) => {
                                                        if layer == HUMAN_LAYER {
                                                            undo_annot = Some(UndoEntry {
                                                                doc_key: doc_key.clone(),
                                                                layer: layer.clone(),
                                                                annot: removed,
                                                            });
                                                        }
                                                        toast = Some((
                                                            "deleted · press t then u to undo"
                                                                .to_string(),
                                                            Instant::now() + Duration::from_secs(4),
                                                        ));
                                                    }
                                                    None => {
                                                        toast = Some((
                                                            "annotation was already gone"
                                                                .to_string(),
                                                            Instant::now() + Duration::from_secs(3),
                                                        ));
                                                    }
                                                }
                                            }
                                            Err(err) => {
                                                toast = Some((
                                                    format!("delete failed: {err:#}"),
                                                    Instant::now() + Duration::from_secs(4),
                                                ));
                                            }
                                        }
                                    }
                                    next_mode = Some(Mode::Reading);
                                    need_clear = true;
                                    need_draw = true;
                                }
                                KeyCode::Char(ch @ '1'..='4') => {
                                    if let Some(picked) = HighlightColor::from_digit(ch) {
                                        match recolor_in_layer(
                                            annot_dir.as_deref(),
                                            &doc_key,
                                            &layer,
                                            id,
                                            picked,
                                        ) {
                                            Ok(committed) => {
                                                refresh_doc!();
                                                let _ = committed;
                                                toast = Some((
                                                    format!("color: {}", picked.name()),
                                                    Instant::now() + Duration::from_secs(2),
                                                ));
                                            }
                                            Err(err) => {
                                                toast = Some((
                                                    format!("recolor failed: {err:#}"),
                                                    Instant::now() + Duration::from_secs(4),
                                                ));
                                            }
                                        }
                                        need_draw = true;
                                    }
                                }
                                KeyCode::Char('y') => {
                                    match current.as_ref().map(annotation_copy_text) {
                                        Some(text) => {
                                            let mut out = io::stdout();
                                            let msg = match copy_to_clipboard(&mut out, &text) {
                                                Ok(()) => "copied annotation".to_string(),
                                                Err(err) => format!("copy failed: {err}"),
                                            };
                                            toast = Some((
                                                msg,
                                                Instant::now() + Duration::from_secs(3),
                                            ));
                                        }
                                        None => {
                                            toast = Some((
                                                "annotation not found".to_string(),
                                                Instant::now() + Duration::from_secs(3),
                                            ));
                                        }
                                    }
                                    next_mode = Some(Mode::Reading);
                                    need_clear = true;
                                    need_draw = true;
                                }
                                _ => {}
                            }
                        }
                        Mode::Docs { filter, selected } => {
                            let active_page_1 = layout.center_page(doc_y, view_h_px) + 1;
                            let active_notes = store.items.len()
                                + agent_stores
                                    .iter()
                                    .map(|(_, s)| s.items.len())
                                    .sum::<usize>();
                            let rows = docs_rows(
                                &sessions,
                                active_idx,
                                active_page_1,
                                active_notes,
                                &shelf_dir,
                                &cwd,
                                filter.as_str(),
                            );
                            let count = rows.len();
                            match key.code {
                                KeyCode::Esc => {
                                    next_mode = Some(Mode::Reading);
                                }
                                KeyCode::Enter => {
                                    match rows.get((*selected).min(count.saturating_sub(1))) {
                                        Some((_, DocRow::Open(idx))) => {
                                            pending = Some(Pending::SwitchTo(*idx));
                                        }
                                        Some((_, DocRow::Target(target))) => {
                                            pending = Some(Pending::Open(target.clone()));
                                        }
                                        None => {
                                            let raw = filter.trim();
                                            if !raw.is_empty() {
                                                pending = Some(Pending::Open(raw.to_string()));
                                            }
                                        }
                                    }
                                    next_mode = Some(Mode::Reading);
                                }
                                KeyCode::Char('x') if ctrl => {
                                    if let Some((_, DocRow::Open(idx))) =
                                        rows.get((*selected).min(count.saturating_sub(1)))
                                    {
                                        pending = Some(Pending::Close(*idx));
                                        next_mode = Some(Mode::Reading);
                                    }
                                }
                                KeyCode::Down => {
                                    if count > 0 {
                                        *selected = (*selected + 1).min(count - 1);
                                    }
                                    need_draw = true;
                                }
                                KeyCode::Up => {
                                    *selected = selected.saturating_sub(1);
                                    need_draw = true;
                                }
                                KeyCode::Backspace => {
                                    filter.pop();
                                    *selected = 0;
                                    need_draw = true;
                                }
                                KeyCode::Char(ch) if !ctrl => {
                                    push_input(filter, &ch.to_string(), 120);
                                    *selected = 0;
                                    need_draw = true;
                                }
                                _ => {}
                            }
                        }
                        Mode::StackAnnotations { selected } => {
                            let rows = stack_rows(&sessions, active_idx, &store, &agent_stores);
                            let count = rows.len();
                            match key.code {
                                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('T') => {
                                    next_mode = Some(Mode::Reading);
                                }
                                KeyCode::Down | KeyCode::Char('j') => {
                                    if count > 0 {
                                        *selected = (*selected + 1).min(count - 1);
                                    }
                                    need_draw = true;
                                }
                                KeyCode::Up | KeyCode::Char('k') => {
                                    *selected = selected.saturating_sub(1);
                                    need_draw = true;
                                }
                                KeyCode::Char('g') => {
                                    *selected = 0;
                                    need_draw = true;
                                }
                                KeyCode::Char('G') => {
                                    *selected = count.saturating_sub(1);
                                    need_draw = true;
                                }
                                KeyCode::Enter => {
                                    if let Some((_, row)) =
                                        rows.get((*selected).min(count.saturating_sub(1)))
                                    {
                                        pending = Some(Pending::Jump {
                                            doc: row.doc,
                                            page: row.page.max(0) as usize,
                                            y: row.y,
                                        });
                                    }
                                    next_mode = Some(Mode::Reading);
                                }
                                _ => {}
                            }
                        }
                        Mode::StackSearch {
                            query,
                            editing,
                            rows,
                            selected,
                            status,
                        } => {
                            if *editing {
                                match key.code {
                                    KeyCode::Esc => {
                                        next_mode = Some(Mode::Reading);
                                    }
                                    KeyCode::Enter => {
                                        let q = query.trim().to_string();
                                        if !q.is_empty() {
                                            last_stack_query = q.clone();
                                            let res = stack_search(
                                                &engine,
                                                password.as_deref(),
                                                &sessions,
                                                active_idx,
                                                &q,
                                                200,
                                                50,
                                                Instant::now() + Duration::from_millis(2_500),
                                            );
                                            *rows = res.hits;
                                            *selected = 0;
                                            *editing = false;
                                            *status = if rows.is_empty() {
                                                "no matches".to_string()
                                            } else {
                                                format!(
                                                    "{} hits across {} docs{}",
                                                    rows.len(),
                                                    res.searched,
                                                    if res.truncated { " (truncated)" } else { "" }
                                                )
                                            };
                                            need_draw = true;
                                        }
                                    }
                                    KeyCode::Backspace => {
                                        query.pop();
                                        need_draw = true;
                                    }
                                    KeyCode::Char(ch)
                                        if !ctrl
                                            && !key.modifiers.contains(KeyModifiers::ALT)
                                            && query.chars().count() < 200 =>
                                    {
                                        query.push(ch);
                                        need_draw = true;
                                    }
                                    _ => {}
                                }
                            } else {
                                match key.code {
                                    KeyCode::Esc => {
                                        next_mode = Some(Mode::Reading);
                                    }
                                    KeyCode::Char('/') => {
                                        *editing = true;
                                        need_draw = true;
                                    }
                                    KeyCode::Down | KeyCode::Char('j') => {
                                        if !rows.is_empty() {
                                            *selected = (*selected + 1).min(rows.len() - 1);
                                        }
                                        need_draw = true;
                                    }
                                    KeyCode::Up | KeyCode::Char('k') => {
                                        *selected = selected.saturating_sub(1);
                                        need_draw = true;
                                    }
                                    KeyCode::Char('g') => {
                                        *selected = 0;
                                        need_draw = true;
                                    }
                                    KeyCode::Char('G') => {
                                        *selected = rows.len().saturating_sub(1);
                                        need_draw = true;
                                    }
                                    KeyCode::Enter => {
                                        let hit = rows
                                            .get((*selected).min(rows.len().saturating_sub(1)))
                                            .cloned();
                                        if let Some(hit) = hit {
                                            let target = sessions.iter().position(|session| {
                                                session.source.state_key == hit.state_key
                                            });
                                            match target {
                                                Some(target_idx) if target_idx == active_idx => {
                                                    jump_to_location!(hit.page, hit.norm_y);
                                                    next_mode = Some(Mode::Reading);
                                                    need_draw = true;
                                                }
                                                Some(target_idx) => {
                                                    let origin = current_origin(
                                                        &source.state_key,
                                                        &layout,
                                                        doc_y,
                                                        active_crop(layout.top_anchor(doc_y).page),
                                                    );
                                                    global_history.push(HistoryEntry {
                                                        from: origin,
                                                        to_identity: links::session_identity(
                                                            &sessions[target_idx].source.state_key,
                                                        ),
                                                        to_local_depth: sessions[target_idx]
                                                            .jump_stack
                                                            .len(),
                                                    });
                                                    pending = Some(Pending::Return {
                                                        doc: target_idx,
                                                        page: hit.page,
                                                        norm_y: hit.norm_y,
                                                    });
                                                    next_mode = Some(Mode::Reading);
                                                    need_draw = true;
                                                }
                                                None => {
                                                    *status = "document was closed".to_string();
                                                    toast = Some((
                                                        "document was closed".to_string(),
                                                        Instant::now() + Duration::from_secs(3),
                                                    ));
                                                    need_draw = true;
                                                }
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        Mode::LinkHints {
                            typed,
                            hints,
                            anchor,
                        } => {
                            if *anchor != (doc_gen, doc_y, scroll_x, view_w_px, view_h_px) {
                                next_mode = Some(Mode::Reading);
                                need_draw = true;
                            } else {
                                match key.code {
                                    KeyCode::Esc | KeyCode::Char(';') => {
                                        next_mode = Some(Mode::Reading);
                                        need_draw = true;
                                    }
                                    KeyCode::Backspace => {
                                        typed.pop();
                                        need_draw = true;
                                    }
                                    KeyCode::Char(ch) if ch.is_ascii_alphabetic() && !ctrl => {
                                        let labels: Vec<String> =
                                            hints.iter().map(|hint| hint.label.clone()).collect();
                                        match hints::feed_hint_key(typed, &labels, ch) {
                                            HintInput::Matched { index, background } => {
                                                let action = hints
                                                    .get(index)
                                                    .map(|hint| hint.action.clone());
                                                next_mode = Some(Mode::Reading);
                                                need_draw = true;
                                                if let Some(action) = action {
                                                    run_link_action!(action, background);
                                                }
                                            }
                                            HintInput::Pending | HintInput::NoMatch => {
                                                need_draw = true;
                                            }
                                        }
                                    }
                                    _ => {
                                        next_mode = Some(Mode::Reading);
                                        need_draw = true;
                                    }
                                }
                            }
                        }
                        Mode::Reading => {
                            if !matches!(
                                key.code,
                                KeyCode::Down
                                    | KeyCode::Up
                                    | KeyCode::Char('j' | 'k' | 'd' | 'u' | 'D')
                            ) {
                                smooth_target = None;
                            }
                            match key.code {
                                KeyCode::Char('c') if ctrl => {
                                    should_quit = true;
                                }
                                KeyCode::Char('q') => {
                                    should_quit = true;
                                }
                                KeyCode::Esc => {
                                    if !search_hits.is_empty() {
                                        search_hits.clear();
                                        search_query.clear();
                                        active_hit = 0;
                                        need_draw = true;
                                    } else if rail_focused {
                                        rail_focused = false;
                                        need_draw = true;
                                    } else {
                                        let cleared = last_text_sel.take().is_some();
                                        if tool != ToolMode::Read {
                                            tool = ToolMode::Read;
                                            toast = Some((
                                                "mode: READ".to_string(),
                                                Instant::now() + Duration::from_secs(2),
                                            ));
                                            need_draw = true;
                                        } else if cleared {
                                            need_draw = true;
                                        }
                                    }
                                }
                                KeyCode::Down | KeyCode::Char('j') if rail_focused => {
                                    rail_selected_doc =
                                        (rail_selected_doc + 1).min(sessions.len() - 1);
                                    need_draw = true;
                                }
                                KeyCode::Up | KeyCode::Char('k') if rail_focused => {
                                    rail_selected_doc = rail_selected_doc.saturating_sub(1);
                                    need_draw = true;
                                }
                                KeyCode::Enter if rail_focused => {
                                    pending = Some(Pending::SwitchTo(rail_selected_doc));
                                    rail_focused = false;
                                }
                                KeyCode::Char('b') if rail_focused => {
                                    rail_focused = false;
                                    need_draw = true;
                                }
                                KeyCode::Down | KeyCode::Char('j') => {
                                    last_scroll_dir = 1;
                                    if view_mode == ViewMode::Continuous
                                        && presenter.transport() != KittyTransport::Direct
                                    {
                                        let max_y = layout.max_scroll_y(view_h_px) as f64;
                                        let base = if smooth_doc_gen == doc_gen {
                                            smooth_target.unwrap_or(doc_y as f64)
                                        } else {
                                            doc_y as f64
                                        };
                                        if smooth_target.is_none() || smooth_doc_gen != doc_gen {
                                            smooth_pos = doc_y as f64;
                                            smooth_doc_gen = doc_gen;
                                            smooth_last_tick = Instant::now();
                                        }
                                        smooth_target =
                                            Some((base + key_step as f64).clamp(0.0, max_y));
                                        need_draw = true;
                                    } else {
                                        smooth_target = None;
                                        let outcome = scroll_step(
                                            key_step as i64,
                                            &mut doc_y,
                                            &layout,
                                            view_h_px,
                                            view_mode,
                                        );
                                        apply_scroll!(outcome);
                                    }
                                }
                                KeyCode::Up | KeyCode::Char('k') => {
                                    last_scroll_dir = -1;
                                    if view_mode == ViewMode::Continuous
                                        && presenter.transport() != KittyTransport::Direct
                                    {
                                        let max_y = layout.max_scroll_y(view_h_px) as f64;
                                        let base = if smooth_doc_gen == doc_gen {
                                            smooth_target.unwrap_or(doc_y as f64)
                                        } else {
                                            doc_y as f64
                                        };
                                        if smooth_target.is_none() || smooth_doc_gen != doc_gen {
                                            smooth_pos = doc_y as f64;
                                            smooth_doc_gen = doc_gen;
                                            smooth_last_tick = Instant::now();
                                        }
                                        smooth_target =
                                            Some((base - key_step as f64).clamp(0.0, max_y));
                                        need_draw = true;
                                    } else {
                                        smooth_target = None;
                                        let outcome = scroll_step(
                                            -(key_step as i64),
                                            &mut doc_y,
                                            &layout,
                                            view_h_px,
                                            view_mode,
                                        );
                                        apply_scroll!(outcome);
                                    }
                                }
                                KeyCode::Char('D') => {
                                    perf_hud = !perf_hud;
                                    toast = None;
                                    need_draw = true;
                                }
                                KeyCode::Char('d') => {
                                    last_scroll_dir = 1;
                                    if view_mode == ViewMode::Continuous
                                        && presenter.transport() != KittyTransport::Direct
                                    {
                                        let max_y = layout.max_scroll_y(view_h_px) as f64;
                                        let base = if smooth_doc_gen == doc_gen {
                                            smooth_target.unwrap_or(doc_y as f64)
                                        } else {
                                            doc_y as f64
                                        };
                                        if smooth_target.is_none() || smooth_doc_gen != doc_gen {
                                            smooth_pos = doc_y as f64;
                                            smooth_doc_gen = doc_gen;
                                            smooth_last_tick = Instant::now();
                                        }
                                        smooth_target =
                                            Some((base + half_y as f64).clamp(0.0, max_y));
                                        need_draw = true;
                                    } else {
                                        smooth_target = None;
                                        let outcome = scroll_step(
                                            half_y as i64,
                                            &mut doc_y,
                                            &layout,
                                            view_h_px,
                                            view_mode,
                                        );
                                        apply_scroll!(outcome);
                                    }
                                }
                                KeyCode::Char('u') => {
                                    last_scroll_dir = -1;
                                    if view_mode == ViewMode::Continuous
                                        && presenter.transport() != KittyTransport::Direct
                                    {
                                        let max_y = layout.max_scroll_y(view_h_px) as f64;
                                        let base = if smooth_doc_gen == doc_gen {
                                            smooth_target.unwrap_or(doc_y as f64)
                                        } else {
                                            doc_y as f64
                                        };
                                        if smooth_target.is_none() || smooth_doc_gen != doc_gen {
                                            smooth_pos = doc_y as f64;
                                            smooth_doc_gen = doc_gen;
                                            smooth_last_tick = Instant::now();
                                        }
                                        smooth_target =
                                            Some((base - half_y as f64).clamp(0.0, max_y));
                                        need_draw = true;
                                    } else {
                                        smooth_target = None;
                                        let outcome = scroll_step(
                                            -(half_y as i64),
                                            &mut doc_y,
                                            &layout,
                                            view_h_px,
                                            view_mode,
                                        );
                                        apply_scroll!(outcome);
                                    }
                                }
                                KeyCode::Char(' ') if shift => {
                                    burst_gate.on_nav_key(
                                        Instant::now(),
                                        key.kind == KeyEventKind::Repeat,
                                    );
                                    nav_key_handled = true;
                                    let current = layout.center_page(doc_y, view_h_px);
                                    let top = layout.page_top(current);
                                    if doc_y > top.saturating_add(metrics.cell_h as u64) {
                                        jump_stack.push(layout.top_anchor(doc_y));
                                        doc_y = top.min(layout.max_scroll_y(view_h_px));
                                        need_draw = true;
                                    } else {
                                        goto_page_top!(current.saturating_sub(1));
                                    }
                                }
                                KeyCode::Char(' ') | KeyCode::PageDown => {
                                    burst_gate.on_nav_key(
                                        Instant::now(),
                                        key.kind == KeyEventKind::Repeat,
                                    );
                                    nav_key_handled = true;
                                    let current = layout.center_page(doc_y, view_h_px);
                                    goto_page_top!(current.saturating_add(1));
                                }
                                KeyCode::PageUp | KeyCode::BackTab => {
                                    burst_gate.on_nav_key(
                                        Instant::now(),
                                        key.kind == KeyEventKind::Repeat,
                                    );
                                    nav_key_handled = true;
                                    let current = layout.center_page(doc_y, view_h_px);
                                    let top = layout.page_top(current);
                                    if doc_y > top.saturating_add(metrics.cell_h as u64) {
                                        jump_stack.push(layout.top_anchor(doc_y));
                                        doc_y = top.min(layout.max_scroll_y(view_h_px));
                                        need_draw = true;
                                    } else {
                                        goto_page_top!(current.saturating_sub(1));
                                    }
                                }
                                KeyCode::Left | KeyCode::Right => {
                                    let right = key_is(&key, KeyCode::Right);
                                    let max_x = layout.max_scroll_x(view_w_px);
                                    if max_x > 0
                                        && ((right && scroll_x < max_x) || (!right && scroll_x > 0))
                                    {
                                        scroll_x = if right {
                                            scroll_x.saturating_add(step_x).min(max_x)
                                        } else {
                                            scroll_x.saturating_sub(step_x)
                                        };
                                        need_draw = true;
                                    } else {
                                        let current = layout.center_page(doc_y, view_h_px);
                                        if right {
                                            goto_page_top!(current.saturating_add(1));
                                        } else {
                                            goto_page_top!(current.saturating_sub(1));
                                        }
                                    }
                                }
                                KeyCode::Char('g') | KeyCode::Home => {
                                    burst_gate.on_nav_key(
                                        Instant::now(),
                                        key.kind == KeyEventKind::Repeat,
                                    );
                                    nav_key_handled = true;
                                    jump_stack.push(layout.top_anchor(doc_y));
                                    if view_mode == ViewMode::Single {
                                        single_page = 0;
                                        rebuild_single!(0u64);
                                        need_draw = true;
                                    } else {
                                        doc_y = 0;
                                        need_draw = true;
                                    }
                                }
                                KeyCode::Char('G') | KeyCode::End => {
                                    burst_gate.on_nav_key(
                                        Instant::now(),
                                        key.kind == KeyEventKind::Repeat,
                                    );
                                    nav_key_handled = true;
                                    goto_page_top!(total_pages as usize - 1);
                                }
                                KeyCode::Backspace => {
                                    let identity = links::session_identity(&source.state_key);
                                    match back_step(
                                        &identity,
                                        jump_stack.len(),
                                        &mut global_history,
                                    ) {
                                        BackStep::CrossDoc(entry) => {
                                            match sessions.iter().position(|session| {
                                                session.source.state_key == entry.from.state_key
                                            }) {
                                                Some(index) => {
                                                    pending = Some(Pending::Return {
                                                        doc: index,
                                                        page: entry.from.page,
                                                        norm_y: entry.from.norm_y,
                                                    });
                                                }
                                                None => {
                                                    toast = Some((
                                                        "previous document was closed".to_string(),
                                                        Instant::now() + Duration::from_secs(2),
                                                    ));
                                                    need_draw = true;
                                                }
                                            }
                                        }
                                        BackStep::Local => {
                                            if let Some(anchor) = jump_stack.pop() {
                                                let page =
                                                    anchor.page.min(total_pages as usize - 1);
                                                if view_mode == ViewMode::Single {
                                                    single_page = page;
                                                    layout = rebuild_layout!();
                                                }
                                                doc_y = layout
                                                    .doc_y_for_top(ScrollAnchor {
                                                        page,
                                                        frac: anchor.frac,
                                                    })
                                                    .min(layout.max_scroll_y(view_h_px));
                                                need_draw = true;
                                            }
                                        }
                                        BackStep::None => {}
                                    }
                                }
                                KeyCode::Char('+') | KeyCode::Char('=') => {
                                    zoom = (zoom * 1.15).min(3.0);
                                    measured = vec![None; total_pages as usize];
                                    relayout_keep_center!(true);
                                }
                                KeyCode::Char('-') => {
                                    zoom = (zoom / 1.15).max(0.4);
                                    measured = vec![None; total_pages as usize];
                                    relayout_keep_center!(true);
                                }
                                KeyCode::Char('0') => {
                                    zoom = 1.0;
                                    measured = vec![None; total_pages as usize];
                                    relayout_keep_center!(false);
                                }
                                KeyCode::Char(ch) if ch == 'F' || (ch == 'f' && shift) => {
                                    next_mode = Some(Mode::StackSearch {
                                        query: last_stack_query.clone(),
                                        editing: true,
                                        rows: Vec::new(),
                                        selected: 0,
                                        status: format!(
                                            "type query · Enter to search {} docs",
                                            sessions.len()
                                        ),
                                    });
                                }
                                KeyCode::Char('f') => {
                                    fit_mode = fit_mode.toggle();
                                    zoom = 1.0;
                                    measured = vec![None; total_pages as usize];
                                    relayout_keep_center!(false);
                                    toast = Some((
                                        format!("fit: {}", fit_mode.label()),
                                        Instant::now() + Duration::from_secs(2),
                                    ));
                                }
                                KeyCode::Char('m') => {
                                    crop_enabled = !crop_enabled;
                                    measured = vec![None; total_pages as usize];
                                    cache.clear();
                                    relayout_keep_center!(false);
                                    toast = Some((
                                        format!(
                                            "crop: {}",
                                            if crop_enabled { "on" } else { "off" }
                                        ),
                                        Instant::now() + Duration::from_secs(2),
                                    ));
                                }
                                KeyCode::Char('p') | KeyCode::Char('i') => {
                                    ink_mode = ink_mode.toggle();
                                    cache.clear();
                                    need_draw = true;
                                    toast = Some((
                                        format!("ink: {}", ink_mode.label()),
                                        Instant::now() + Duration::from_secs(2),
                                    ));
                                }
                                KeyCode::Char('c') => {
                                    let anchor = layout.top_anchor(doc_y);
                                    view_mode = view_mode.toggle();
                                    single_page = anchor.page.min(total_pages as usize - 1);
                                    layout = rebuild_layout!();
                                    doc_y = layout
                                        .doc_y_for_top(ScrollAnchor {
                                            page: single_page,
                                            frac: anchor.frac,
                                        })
                                        .min(layout.max_scroll_y(view_h_px));
                                    scroll_x = 0;
                                    toast = Some((
                                        match view_mode {
                                            ViewMode::Continuous => "view: continuous".to_string(),
                                            ViewMode::Single => "view: single page".to_string(),
                                        },
                                        Instant::now() + Duration::from_secs(2),
                                    ));
                                    need_clear = true;
                                    need_draw = true;
                                }
                                KeyCode::Tab => {
                                    tool = tool.next();
                                    need_draw = true;
                                }
                                KeyCode::Char(ch) if ch == 'S' || (ch == 's' && shift) => {
                                    if seamless {
                                        toast = Some((
                                            "seamless article · single column".to_string(),
                                            Instant::now() + Duration::from_secs(2),
                                        ));
                                        need_draw = true;
                                    } else if metrics.cols < SPREAD_MIN_COLS
                                        || view_mode != ViewMode::Continuous
                                    {
                                        toast = Some((
                                            "spread needs >=160 cols in continuous view"
                                                .to_string(),
                                            Instant::now() + Duration::from_secs(2),
                                        ));
                                        need_draw = true;
                                    } else {
                                        spread = spread.toggle();
                                        measured.fill(None);
                                        cache.clear();
                                        if let Some(old) = next_gpu_strip.take() {
                                            let mut out = io::stdout();
                                            let _ = delete_image(&mut out, old.image_id);
                                        }
                                        if let Some(old) = gpu_strip.take() {
                                            let mut out = io::stdout();
                                            let _ = delete_image(&mut out, old.image_id);
                                            if shown_id == Some(old.image_id) {
                                                shown_id = None;
                                            }
                                        }
                                        need_clear = true;
                                        need_draw = true;
                                        toast = Some((
                                            format!("spread: {}", spread.label()),
                                            Instant::now() + Duration::from_secs(2),
                                        ));
                                    }
                                }
                                KeyCode::Char('s') => {
                                    last_text_sel = None;
                                    tool = ToolMode::Snip;
                                    need_draw = true;
                                }
                                KeyCode::Char(ch) if ch == 'H' || (ch == 'h' && shift) => {
                                    if sessions.len() <= 1 {
                                        toast = Some((
                                            "only 1 doc open · press b to open another".to_string(),
                                            Instant::now() + Duration::from_secs(2),
                                        ));
                                        need_draw = true;
                                    } else {
                                        let target = if active_idx == 0 {
                                            sessions.len() - 1
                                        } else {
                                            active_idx - 1
                                        };
                                        pending = Some(Pending::SwitchTo(target));
                                    }
                                }
                                KeyCode::Char(ch) if ch == 'L' || (ch == 'l' && shift) => {
                                    if sessions.len() <= 1 {
                                        toast = Some((
                                            "only 1 doc open · press b to open another".to_string(),
                                            Instant::now() + Duration::from_secs(2),
                                        ));
                                        need_draw = true;
                                    } else {
                                        let target = (active_idx + 1) % sessions.len();
                                        pending = Some(Pending::SwitchTo(target));
                                    }
                                }
                                KeyCode::Char('h') => {
                                    let selected = last_text_sel.take().filter(|sel| {
                                        sel.doc_gen == doc_gen && !sel.rects.is_empty()
                                    });
                                    match selected {
                                        Some(sel) => {
                                            let union = bounding_norm_rect(&sel.rects)
                                                .unwrap_or(sel.rects[0]);
                                            save_highlight!(sel.page, union, sel.rects, sel.text);
                                        }
                                        None => {
                                            tool = ToolMode::Highlight;
                                            need_draw = true;
                                        }
                                    }
                                }
                                KeyCode::Char('a') => {
                                    let selected = last_text_sel.take().filter(|sel| {
                                        sel.doc_gen == doc_gen && !sel.rects.is_empty()
                                    });
                                    match selected {
                                        Some(sel) => {
                                            let union = bounding_norm_rect(&sel.rects)
                                                .unwrap_or(sel.rects[0]);
                                            next_mode = Some(Mode::NoteInput {
                                                target: NoteTarget::New {
                                                    doc_key: annot_key.clone(),
                                                    page: sel.page as i32,
                                                    rect: union,
                                                    rects: sel.rects,
                                                    quote: sel.text,
                                                },
                                                text: String::new(),
                                            });
                                            need_draw = true;
                                        }
                                        None => {
                                            tool = ToolMode::Note;
                                            need_draw = true;
                                        }
                                    }
                                }
                                KeyCode::Char(ch @ '1'..='4') => {
                                    if let Some(picked) = HighlightColor::from_digit(ch) {
                                        color = picked;
                                        toast = Some((
                                            format!("color: {}", color.name()),
                                            Instant::now() + Duration::from_secs(2),
                                        ));
                                        need_draw = true;
                                    }
                                }
                                KeyCode::Char('y')
                                    if last_text_sel
                                        .as_ref()
                                        .is_some_and(|sel| sel.doc_gen == doc_gen) =>
                                {
                                    if let Some(sel) = last_text_sel.as_ref() {
                                        let text = sel.text.clone();
                                        let mut out = io::stdout();
                                        let msg = match copy_to_clipboard(&mut out, &text) {
                                            Ok(()) => {
                                                format!("copied {} chars", text.chars().count())
                                            }
                                            Err(err) => format!("copy failed: {err}"),
                                        };
                                        toast =
                                            Some((msg, Instant::now() + Duration::from_secs(3)));
                                        need_draw = true;
                                    }
                                }
                                KeyCode::Char('y') | KeyCode::Char('@') => {
                                    let page = layout.center_page(doc_y, view_h_px);
                                    if let Some(rect) = layout.visible_page_rect(
                                        page, doc_y, scroll_x, view_w_px, view_h_px,
                                    ) && let Some(slot) = layout
                                        .slot_for_page(page)
                                        .and_then(|si| layout.slots.get(si))
                                        .copied()
                                    {
                                        match trigger_handoff(
                                            &doc,
                                            &abs_path,
                                            page as i32,
                                            active_crop(page),
                                            slot.w,
                                            slot.h,
                                            rect,
                                        ) {
                                            Ok(msg) => {
                                                toast = Some((
                                                    msg,
                                                    Instant::now() + Duration::from_secs(4),
                                                ));
                                            }
                                            Err(err) => {
                                                toast = Some((
                                                    format!("handoff failed: {err:#}"),
                                                    Instant::now() + Duration::from_secs(4),
                                                ));
                                            }
                                        }
                                        need_draw = true;
                                    }
                                }
                                KeyCode::Char('t') | KeyCode::Char('A') => {
                                    next_mode = Some(Mode::Annotations {
                                        filter: String::new(),
                                        filtering: false,
                                        selected: 0,
                                        author_filter: AuthorFilter::All,
                                        confirm_delete: None,
                                    });
                                }
                                KeyCode::Char('T') => {
                                    next_mode = Some(Mode::StackAnnotations { selected: 0 });
                                }
                                KeyCode::Char('B') => {
                                    if metrics.cols < RAIL_SHOW_COLS && !rail_visible {
                                        toast = Some((
                                            "rail needs >=140 cols".to_string(),
                                            Instant::now() + Duration::from_secs(2),
                                        ));
                                        need_draw = true;
                                    } else {
                                        rail_pinned = !rail_pinned;
                                        measured = vec![None; total_pages as usize];
                                        need_clear = true;
                                        need_draw = true;
                                    }
                                }
                                KeyCode::Char('b') => {
                                    if rail_cols > 0 {
                                        rail_focused = !rail_focused;
                                        rail_selected_doc = active_idx;
                                        need_draw = true;
                                    } else {
                                        next_mode = Some(Mode::Docs {
                                            filter: String::new(),
                                            selected: 0,
                                        });
                                    }
                                }
                                KeyCode::Char('\'') | KeyCode::Char('`') => {
                                    if sessions.len() <= 1 {
                                        toast = Some((
                                            "only 1 doc open · press b to open another".to_string(),
                                            Instant::now() + Duration::from_secs(2),
                                        ));
                                        need_draw = true;
                                    } else if prev_idx
                                        .is_some_and(|p| p != active_idx && p < sessions.len())
                                    {
                                        pending = Some(Pending::Swap);
                                    } else {
                                        let target = (active_idx + 1) % sessions.len();
                                        pending = Some(Pending::SwitchTo(target));
                                    }
                                }
                                KeyCode::Char('[') => {
                                    if sessions.len() <= 1 {
                                        toast = Some((
                                            "only 1 doc open · press b to open another".to_string(),
                                            Instant::now() + Duration::from_secs(2),
                                        ));
                                        need_draw = true;
                                    } else {
                                        let target = if active_idx == 0 {
                                            sessions.len() - 1
                                        } else {
                                            active_idx - 1
                                        };
                                        pending = Some(Pending::SwitchTo(target));
                                    }
                                }
                                KeyCode::Char(']') => {
                                    if sessions.len() <= 1 {
                                        toast = Some((
                                            "only 1 doc open · press b to open another".to_string(),
                                            Instant::now() + Duration::from_secs(2),
                                        ));
                                        need_draw = true;
                                    } else {
                                        let target = (active_idx + 1) % sessions.len();
                                        pending = Some(Pending::SwitchTo(target));
                                    }
                                }
                                KeyCode::Char('x') => {
                                    pending = Some(Pending::CloseActive);
                                }
                                KeyCode::Char('v') => {
                                    agent_hidden = !agent_hidden;
                                    toast = Some((
                                        if agent_hidden {
                                            "agent layer hidden".to_string()
                                        } else {
                                            "agent layer visible".to_string()
                                        },
                                        Instant::now() + Duration::from_secs(2),
                                    ));
                                    need_draw = true;
                                }
                                KeyCode::Char('?') => {
                                    next_mode = Some(Mode::Help { scroll: 0 });
                                }
                                KeyCode::Char('o') => {
                                    next_mode = Some(Mode::Outline {
                                        filter: String::new(),
                                        selected: 0,
                                    });
                                }
                                KeyCode::Char('/') => {
                                    next_mode = Some(Mode::SearchInput {
                                        query: search_query.clone(),
                                    });
                                }
                                KeyCode::Char(';') => {
                                    let hints = visible_link_hints(
                                        &layout,
                                        &doc,
                                        doc_gen,
                                        &mut link_cache,
                                        &active_crop,
                                        doc_y,
                                        scroll_x,
                                        view_w_px,
                                        view_h_px,
                                    );
                                    if hints.is_empty() {
                                        toast = Some((
                                            "no links on screen".to_string(),
                                            Instant::now() + Duration::from_secs(2),
                                        ));
                                        need_draw = true;
                                    } else {
                                        next_mode = Some(Mode::LinkHints {
                                            typed: String::new(),
                                            hints,
                                            anchor: (
                                                doc_gen, doc_y, scroll_x, view_w_px, view_h_px,
                                            ),
                                        });
                                    }
                                }
                                KeyCode::Char('n') | KeyCode::Char('N')
                                    if !search_hits.is_empty() =>
                                {
                                    let len = search_hits.len();
                                    let forward = key_is(&key, KeyCode::Char('n')) && !shift;
                                    active_hit = if forward {
                                        (active_hit + 1) % len
                                    } else {
                                        (active_hit + len - 1) % len
                                    };
                                    jump_to_location!(
                                        search_hits[active_hit].page_index.max(0) as usize,
                                        search_hits[active_hit].norm_y0
                                    );
                                    need_draw = true;
                                }
                                _ => {}
                            }
                        }
                    }
                    if let Some(next) = next_mode {
                        mode = next;
                        need_draw = true;
                    }
                    if !nav_key_handled {
                        reset_burst!();
                    }
                }
                Event::Mouse(_) if matches!(mode, Mode::LinkHints { .. }) => {
                    burst_gate.reset();
                    mode = Mode::Reading;
                    need_draw = true;
                }
                Event::Mouse(mouse) if matches!(mode, Mode::Reading) => {
                    reset_burst!();
                    let released_drag =
                        if matches!(mouse.kind, MouseEventKind::Up(MouseButton::Left)) {
                            drag.take()
                        } else {
                            None
                        };
                    let Some(vx) =
                        mouse_col_to_viewport_x(mouse.column, rail_cols, metrics.cell_w, view_w_px)
                    else {
                        if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) {
                            let center_page = layout.center_page(doc_y, view_h_px);
                            match rail_click_target(
                                &sessions,
                                active_idx,
                                mouse.row as usize,
                                metrics,
                                center_page,
                            ) {
                                Some(RailClick::Doc(index)) => {
                                    pending = Some(Pending::SwitchTo(index));
                                    rail_focused = true;
                                    need_draw = true;
                                }
                                Some(RailClick::Outline(page)) => {
                                    pending = Some(Pending::Jump {
                                        doc: active_idx,
                                        page,
                                        y: 0.0,
                                    });
                                    rail_focused = true;
                                    need_draw = true;
                                }
                                None => {}
                            }
                        }
                        continue;
                    };
                    let vy = (mouse.row as u32 * metrics.cell_h + metrics.cell_h / 2)
                        .min(view_h_px.saturating_sub(1));
                    let y_off = layout.y_offset(view_h_px);
                    let dx = scroll_x.saturating_add(vx);
                    let dy = doc_y.saturating_add(vy as u64).saturating_sub(y_off);
                    match mouse.kind {
                        MouseEventKind::ScrollDown => {
                            scroll_delta_ticks = scroll_delta_ticks.saturating_add(1);
                        }
                        MouseEventKind::ScrollUp => {
                            scroll_delta_ticks = scroll_delta_ticks.saturating_sub(1);
                        }
                        MouseEventKind::Down(MouseButton::Left) => {
                            if last_text_sel.take().is_some() {
                                need_draw = true;
                            }
                            if mouse.row < canvas_rows
                                && let Some((start_page, _, _)) =
                                    layout.viewport_to_page(vx, vy, doc_y, scroll_x, view_h_px)
                            {
                                drag = Some(DragState {
                                    page: start_page,
                                    doc_gen,
                                    start_doc: (dx, dy),
                                    cur_doc: (dx, dy),
                                });
                            }
                        }
                        MouseEventKind::Drag(MouseButton::Left) => {
                            if let Some(state) = &mut drag {
                                state.cur_doc = (dx, dy);
                                need_draw = true;
                            }
                        }
                        MouseEventKind::Up(MouseButton::Left) => {
                            if let Some(state) = released_drag {
                                let dw = state.start_doc.0.abs_diff(state.cur_doc.0);
                                let dh = state.start_doc.1.abs_diff(state.cur_doc.1);
                                let is_drag =
                                    dw >= 2 * metrics.cell_w || dh >= metrics.cell_h as u64;
                                if is_drag {
                                    if let Some(si) = layout.slot_for_page(state.page) {
                                        let slot = layout.slots[si];
                                        let sx = layout.strip_x(si);
                                        let crop = active_crop(state.page);
                                        let to_page = |x: u32, y: u64| -> (i64, i64) {
                                            let px = x as i64 - sx as i64;
                                            let py = y as i64 - slot.y as i64;
                                            (
                                                px.clamp(0, slot.w.saturating_sub(1) as i64),
                                                py.clamp(0, slot.h.saturating_sub(1) as i64),
                                            )
                                        };
                                        let (ax, ay) =
                                            to_page(state.start_doc.0, state.start_doc.1);
                                        let (bx, by) = to_page(state.cur_doc.0, state.cur_doc.1);
                                        let x0 = ax.min(bx) as u32;
                                        let y0 = ay.min(by) as u32;
                                        let x1 = (ax.max(bx) as u32 + 1).min(slot.w);
                                        let y1 = (ay.max(by) as u32 + 1).min(slot.h);
                                        let rect = PixelRect {
                                            x: x0.min(x1.saturating_sub(1)),
                                            y: y0.min(y1.saturating_sub(1)),
                                            w: x1.saturating_sub(x0).max(1),
                                            h: y1.saturating_sub(y0).max(1),
                                        };
                                        let norm =
                                            NormRect::from_cropped_px(crop, slot.w, slot.h, rect);
                                        match tool {
                                            ToolMode::Snip => {
                                                match trigger_handoff(
                                                    &doc,
                                                    &abs_path,
                                                    state.page as i32,
                                                    crop,
                                                    slot.w,
                                                    slot.h,
                                                    rect,
                                                ) {
                                                    Ok(msg) => {
                                                        toast = Some((
                                                            msg,
                                                            Instant::now() + Duration::from_secs(4),
                                                        ));
                                                    }
                                                    Err(err) => {
                                                        toast = Some((
                                                            format!("handoff failed: {err:#}"),
                                                            Instant::now() + Duration::from_secs(4),
                                                        ));
                                                    }
                                                }
                                            }
                                            ToolMode::Highlight => {
                                                if store.read_only {
                                                    toast = Some((
                                                        "annotations are read-only".to_string(),
                                                        Instant::now() + Duration::from_secs(3),
                                                    ));
                                                } else {
                                                    let selection =
                                                        select_text_between_cropped_pixels(
                                                            &doc,
                                                            state.page as i32,
                                                            crop,
                                                            slot.w,
                                                            slot.h,
                                                            (ax.max(0) as u32, ay.max(0) as u32),
                                                            (bx.max(0) as u32, by.max(0) as u32),
                                                        );
                                                    let (union, rects, quote) = match selection {
                                                        Some(sel) => (
                                                            bounding_norm_rect(&sel.rects)
                                                                .unwrap_or(norm),
                                                            sel.rects,
                                                            sel.quote,
                                                        ),
                                                        None => (
                                                            norm,
                                                            Vec::new(),
                                                            extract_text_in_cropped_rect(
                                                                &doc,
                                                                state.page as i32,
                                                                crop,
                                                                slot.w,
                                                                slot.h,
                                                                rect,
                                                            )
                                                            .unwrap_or_default(),
                                                        ),
                                                    };
                                                    let page_i = state.page as i32;
                                                    match annot_dir.as_deref() {
                                                        Some(dir) => {
                                                            match annotations::transact_layer(
                                                                dir,
                                                                &annot_key,
                                                                HUMAN_LAYER,
                                                                |disk| {
                                                                    if rects.is_empty() {
                                                                        disk.add(
                                                                            page_i,
                                                                            AnnotKind::Highlight,
                                                                            color,
                                                                            union,
                                                                            &quote,
                                                                            "",
                                                                            now_ms(),
                                                                        );
                                                                    } else {
                                                                        disk.add_with_rects(
                                                                            page_i,
                                                                            AnnotKind::Highlight,
                                                                            color,
                                                                            union,
                                                                            rects.clone(),
                                                                            &quote,
                                                                            "",
                                                                            now_ms(),
                                                                        );
                                                                    }
                                                                    Ok(())
                                                                },
                                                            ) {
                                                                Ok(((), committed)) => {
                                                                    adopt_commit!(
                                                                        annot_key.clone(),
                                                                        HUMAN_LAYER,
                                                                        committed
                                                                    );
                                                                    toast = Some((
                                                                        "highlight saved · click it to edit/delete · t drawer"
                                                                            .to_string(),
                                                                        Instant::now()
                                                                            + Duration::from_secs(3),
                                                                    ));
                                                                }
                                                                Err(err) => {
                                                                    toast = Some((
                                                                        format!(
                                                                            "save failed: {err:#}"
                                                                        ),
                                                                        Instant::now()
                                                                            + Duration::from_secs(
                                                                                4,
                                                                            ),
                                                                    ));
                                                                }
                                                            }
                                                        }
                                                        None => {
                                                            toast = Some((
                                                                "annotations directory unavailable"
                                                                    .to_string(),
                                                                Instant::now()
                                                                    + Duration::from_secs(4),
                                                            ));
                                                        }
                                                    }
                                                }
                                            }
                                            ToolMode::Note => {
                                                if store.read_only {
                                                    toast = Some((
                                                        "annotations are read-only".to_string(),
                                                        Instant::now() + Duration::from_secs(3),
                                                    ));
                                                } else {
                                                    let selection =
                                                        select_text_between_cropped_pixels(
                                                            &doc,
                                                            state.page as i32,
                                                            crop,
                                                            slot.w,
                                                            slot.h,
                                                            (ax.max(0) as u32, ay.max(0) as u32),
                                                            (bx.max(0) as u32, by.max(0) as u32),
                                                        );
                                                    let (note_rect, note_rects, quote) =
                                                        match selection {
                                                            Some(sel) => {
                                                                let union =
                                                                    bounding_norm_rect(&sel.rects)
                                                                        .unwrap_or(norm);
                                                                (union, sel.rects, sel.quote)
                                                            }
                                                            None => {
                                                                let quote =
                                                                    extract_text_in_cropped_rect(
                                                                        &doc,
                                                                        state.page as i32,
                                                                        crop,
                                                                        slot.w,
                                                                        slot.h,
                                                                        rect,
                                                                    )
                                                                    .unwrap_or_default();
                                                                (norm, Vec::new(), quote)
                                                            }
                                                        };
                                                    mode = Mode::NoteInput {
                                                        target: NoteTarget::New {
                                                            doc_key: annot_key.clone(),
                                                            page: state.page as i32,
                                                            rect: note_rect,
                                                            rects: note_rects,
                                                            quote,
                                                        },
                                                        text: String::new(),
                                                    };
                                                }
                                            }
                                            ToolMode::Read => {
                                                let page_i = state.page as i32;
                                                let selection = select_text_between_cropped_pixels(
                                                    &doc,
                                                    page_i,
                                                    crop,
                                                    slot.w,
                                                    slot.h,
                                                    (ax.max(0) as u32, ay.max(0) as u32),
                                                    (bx.max(0) as u32, by.max(0) as u32),
                                                );
                                                let (rects, text) = match selection {
                                                    Some(sel) => (sel.rects, sel.quote),
                                                    None => (
                                                        Vec::new(),
                                                        extract_text_in_cropped_rect(
                                                            &doc, page_i, crop, slot.w, slot.h,
                                                            rect,
                                                        )
                                                        .unwrap_or_default(),
                                                    ),
                                                };
                                                let text = collapse_selection_text(&text);
                                                if text.is_empty() {
                                                    last_text_sel = None;
                                                } else {
                                                    let mut out = io::stdout();
                                                    match copy_to_clipboard(&mut out, &text) {
                                                        Ok(()) => {
                                                            toast = Some((
                                                                format!(
                                                                    "copied {} chars · h highlight · a note · y copy",
                                                                    text.chars().count()
                                                                ),
                                                                Instant::now()
                                                                    + Duration::from_secs(4),
                                                            ));
                                                        }
                                                        Err(err) => {
                                                            toast = Some((
                                                                format!("copy failed: {err}"),
                                                                Instant::now()
                                                                    + Duration::from_secs(4),
                                                            ));
                                                        }
                                                    }
                                                    last_text_sel = Some(TextSelection {
                                                        doc_gen,
                                                        page: state.page,
                                                        rects,
                                                        text,
                                                    });
                                                }
                                            }
                                        }
                                    }
                                } else if let Some((page, px_x, px_y)) =
                                    layout.viewport_to_page(vx, vy, doc_y, scroll_x, view_h_px)
                                    && let Some(si) = layout.slot_for_page(page)
                                {
                                    {
                                        let slot = layout.slots[si];
                                        let crop = active_crop(page);
                                        let cw = slot.w.max(1) as f32;
                                        let ch = slot.h.max(1) as f32;
                                        let nx = (crop.left
                                            + (px_x as f32 / cw) * crop.width_frac())
                                        .clamp(0.0, 1.0);
                                        let ny = (crop.top
                                            + (px_y as f32 / ch) * crop.height_frac())
                                        .clamp(0.0, 1.0);
                                        let tol_x = (metrics.cell_w as f32 * 1.2)
                                            / slot.w.max(1) as f32
                                            * crop.width_frac();
                                        let tol_y = (metrics.cell_h as f32 * 1.2)
                                            / slot.h.max(1) as f32
                                            * crop.height_frac();
                                        let mut hit: Option<(String, u64)> = None;
                                        let badge_size = ((metrics.cell_w * 4) / 5).max(8);
                                        let mut layers: Vec<(String, &AnnotationStore)> =
                                            vec![(HUMAN_LAYER.to_string(), &store)];
                                        if !agent_hidden {
                                            for (slug, layer) in &agent_stores {
                                                layers.push((slug.clone(), layer));
                                            }
                                        }
                                        for (slug, layer) in &layers {
                                            for annot in layer.on_page(page as i32) {
                                                if annot.kind != AnnotKind::Note {
                                                    continue;
                                                }
                                                let Some(norm) = annot.norm_rect() else {
                                                    continue;
                                                };
                                                let badge = badge_norm_rect(
                                                    norm, crop, slot.w, slot.h, badge_size,
                                                );
                                                if badge.contains(nx, ny, 0.0, 0.0) {
                                                    hit = Some((slug.clone(), annot.id));
                                                    break;
                                                }
                                            }
                                            if hit.is_some() {
                                                break;
                                            }
                                        }
                                        if hit.is_none() {
                                            for (slug, layer) in &layers {
                                                if let Some(id) = layer.hit_test(
                                                    page as i32,
                                                    nx,
                                                    ny,
                                                    tol_x,
                                                    tol_y,
                                                ) {
                                                    hit = Some((slug.clone(), id));
                                                    break;
                                                }
                                            }
                                        }

                                        if let Some((layer, id)) = hit {
                                            mode = Mode::AnnotView {
                                                doc_key: annot_key.clone(),
                                                layer,
                                                id,
                                            };
                                            need_clear = true;
                                        } else if tool == ToolMode::Note {
                                            if store.read_only {
                                                toast = Some((
                                                    "annotations are read-only".to_string(),
                                                    Instant::now() + Duration::from_secs(3),
                                                ));
                                            } else {
                                                let point = NormRect::new_clamped(nx, ny, nx, ny)
                                                    .unwrap_or(NormRect {
                                                        x0: nx,
                                                        y0: ny,
                                                        x1: nx,
                                                        y1: ny,
                                                    });
                                                mode = Mode::NoteInput {
                                                    target: NoteTarget::New {
                                                        doc_key: annot_key.clone(),
                                                        page: page as i32,
                                                        rect: point,
                                                        rects: Vec::new(),
                                                        quote: String::new(),
                                                    },
                                                    text: String::new(),
                                                };
                                            }
                                        } else {
                                            let mut blocked = false;
                                            let action = link_at_cropped_pixel(
                                                &mut link_cache,
                                                doc_gen,
                                                &doc,
                                                page,
                                                crop,
                                                slot.w,
                                                slot.h,
                                                px_x,
                                                px_y,
                                            )
                                            .map(|(_, action)| action)
                                            .or_else(|| {
                                                let target = link_target_at_cropped_pixel(
                                                    &doc,
                                                    page as i32,
                                                    crop,
                                                    slot.w,
                                                    slot.h,
                                                    px_x,
                                                    px_y,
                                                )?;
                                                match links::classify(&target, None) {
                                                    Some((_, action)) => Some(action),
                                                    None => {
                                                        blocked = true;
                                                        None
                                                    }
                                                }
                                            });
                                            match action {
                                                Some(action) => {
                                                    let background = mouse
                                                        .modifiers
                                                        .contains(KeyModifiers::SHIFT)
                                                        || mouse
                                                            .modifiers
                                                            .contains(KeyModifiers::ALT);
                                                    run_link_action!(action, background);
                                                }
                                                None if blocked => {
                                                    toast = Some((
                                                        "blocked link".to_string(),
                                                        Instant::now() + Duration::from_secs(4),
                                                    ));
                                                }
                                                None => {}
                                            }
                                        }
                                    }
                                }
                                need_draw = true;
                            }
                        }
                        _ => {}
                    }
                }
                Event::Paste(text) => {
                    reset_burst!();
                    match &mut mode {
                        Mode::SearchInput { query } => {
                            push_input(query, &text, 200);
                            need_draw = true;
                        }
                        Mode::Outline { filter, selected } => {
                            push_input(filter, &text, 80);
                            *selected = 0;
                            need_draw = true;
                        }
                        Mode::NoteInput { text: body, .. } => {
                            push_input(body, &text, 4000);
                            need_draw = true;
                        }
                        Mode::Annotations {
                            filter, filtering, ..
                        } if *filtering => {
                            push_input(filter, &text, 80);
                            need_draw = true;
                        }
                        Mode::Docs { filter, selected } => {
                            push_input(filter, &text, 120);
                            *selected = 0;
                            need_draw = true;
                        }
                        _ => {}
                    }
                }
                Event::Resize(_, _) => {
                    burst_gate.reset();
                    drag = None;
                    smooth_target = None;
                    need_clear = true;
                    need_draw = true;
                }
                Event::FocusGained => {
                    let updated = probe_theme(Duration::from_millis(80));
                    if updated.source == ThemeSource::Osc && updated != theme {
                        theme = updated;
                        cache.clear();
                        need_draw = true;
                    }
                    if let Some(ctl_server) = server.as_ref() {
                        let _ = ctl_server.update_index(|entry| entry.last_focus_ms = now_ms());
                    }
                    if let Some(dir) = annot_dir.as_deref() {
                        let fingerprint = annotations::layer_mtime_fingerprint(dir, &annot_key);
                        if fingerprint != layer_fp {
                            reload_layers_local!();
                            need_draw = true;
                        }
                    }
                }
                _ => {}
            }
        }

        if scroll_delta_ticks != 0 {
            let ticks = std::mem::take(&mut scroll_delta_ticks);
            let dy = (ticks as i64).saturating_mul(wheel_step as i64);
            last_scroll_dir = if dy >= 0 { 1 } else { -1 };
            if view_mode == ViewMode::Continuous && presenter.transport() != KittyTransport::Direct
            {
                let max_y = layout.max_scroll_y(view_h_px) as f64;
                let base = if smooth_doc_gen == doc_gen {
                    smooth_target.unwrap_or(doc_y as f64)
                } else {
                    doc_y as f64
                };
                if smooth_target.is_none() || smooth_doc_gen != doc_gen {
                    smooth_pos = doc_y as f64;
                    smooth_doc_gen = doc_gen;
                    smooth_last_tick = Instant::now();
                    next_anim_at = Instant::now();
                }
                smooth_target = Some((base + dy as f64).clamp(0.0, max_y));
                need_draw = true;
            } else {
                smooth_target = None;
                let outcome = scroll_step(dy, &mut doc_y, &layout, view_h_px, view_mode);
                apply_scroll!(outcome);
            }
        }

        {
            let session = &mut sessions[active_idx];
            session.total_pages = total_pages;
            session.abs_path = abs_path;
            session.dims = dims;
            session.crops = crops;
            session.outline = outline;
            session.human_store = store;
            session.agent_stores = agent_stores;
            session.view_mode = view_mode;
            session.fit_mode = fit_mode;
            session.crop_enabled = crop_enabled;
            session.ink_mode = ink_mode;
            session.zoom = zoom;
            session.single_page = single_page;
            session.spread = spread;
            session.doc_y = doc_y;
            session.scroll_x = scroll_x;
            session.measured = measured;
            session.doc_gen = doc_gen;
            session.jump_stack = jump_stack;
            session.search_query = search_query;
            session.search_hits = search_hits;
            session.active_hit = active_hit;
            session.last_mtime = last_mtime;
            session.last_view = last_view;
            session.layer_fp = layer_fp;
        }

        if let Some(action) = pending.take() {
            reset_burst!();
            match action {
                Pending::SwitchTo(index) => {
                    if index < sessions.len() && index != active_idx {
                        let res = sessions[index]
                            .ensure_loaded(
                                &engine,
                                password.as_deref(),
                                annot_dir.as_deref(),
                                view_w_px,
                                view_h_px,
                                metrics,
                            )
                            .and_then(|(maybe_pdf, _)| match maybe_pdf {
                                Some(pdf) => Ok(pdf),
                                None => engine.open(&sessions[index].abs_path, password.as_deref()),
                            });
                        match res {
                            Ok(fresh) => {
                                prev_idx = Some(active_idx);
                                active_idx = index;
                                doc = fresh;
                                opened_key = sessions[index].source.state_key.clone();
                                opened_gen = sessions[index].doc_gen;
                                sessions[active_idx].unseen_by = None;
                                rail_selected_doc = active_idx;
                                need_clear = rail_cols > 0;
                                need_draw = true;
                            }
                            Err(err) => {
                                toast = Some((
                                    format!("open failed: {err:#}"),
                                    Instant::now() + Duration::from_secs(4),
                                ));
                            }
                        }
                    }
                }
                Pending::Jump {
                    doc: target,
                    page,
                    y,
                } => {
                    if target < sessions.len() {
                        let res = sessions[target]
                            .ensure_loaded(
                                &engine,
                                password.as_deref(),
                                annot_dir.as_deref(),
                                view_w_px,
                                view_h_px,
                                metrics,
                            )
                            .and_then(|(maybe_pdf, _)| match maybe_pdf {
                                Some(pdf) => Ok(pdf),
                                None => {
                                    engine.open(&sessions[target].abs_path, password.as_deref())
                                }
                            });
                        match res {
                            Ok(fresh) => {
                                if target != active_idx {
                                    prev_idx = Some(active_idx);
                                }
                                active_idx = target;
                                doc = fresh;
                                opened_key = sessions[target].source.state_key.clone();
                                opened_gen = sessions[target].doc_gen;
                                sessions[active_idx].unseen_by = None;
                                jump_to(
                                    &mut sessions[active_idx],
                                    page,
                                    y.clamp(0.0, 1.0),
                                    metrics,
                                    view_w_px,
                                    view_h_px,
                                );
                                rail_selected_doc = active_idx;
                                need_clear = rail_cols > 0;
                                need_draw = true;
                            }
                            Err(err) => {
                                toast = Some((
                                    format!("open failed: {err:#}"),
                                    Instant::now() + Duration::from_secs(4),
                                ));
                            }
                        }
                    }
                }
                Pending::Return {
                    doc: target,
                    page,
                    norm_y,
                } => {
                    if target < sessions.len() {
                        let res = sessions[target]
                            .ensure_loaded(
                                &engine,
                                password.as_deref(),
                                annot_dir.as_deref(),
                                view_w_px,
                                view_h_px,
                                metrics,
                            )
                            .and_then(|(maybe_pdf, _)| match maybe_pdf {
                                Some(pdf) => Ok(pdf),
                                None => {
                                    engine.open(&sessions[target].abs_path, password.as_deref())
                                }
                            });
                        match res {
                            Ok(fresh) => {
                                if target != active_idx {
                                    prev_idx = Some(active_idx);
                                }
                                active_idx = target;
                                doc = fresh;
                                opened_key = sessions[target].source.state_key.clone();
                                opened_gen = sessions[target].doc_gen;
                                sessions[active_idx].unseen_by = None;
                                set_session_anchor(
                                    &mut sessions[active_idx],
                                    page,
                                    norm_y,
                                    view_w_px,
                                    view_h_px,
                                    metrics,
                                );
                                rail_selected_doc = active_idx;
                                need_clear = rail_cols > 0;
                                need_draw = true;
                            }
                            Err(err) => {
                                toast = Some((
                                    format!("open failed: {err:#}"),
                                    Instant::now() + Duration::from_secs(4),
                                ));
                            }
                        }
                    }
                }
                Pending::Swap => {
                    if let Some(prev) = prev_idx
                        && prev < sessions.len()
                        && prev != active_idx
                    {
                        let res = sessions[prev]
                            .ensure_loaded(
                                &engine,
                                password.as_deref(),
                                annot_dir.as_deref(),
                                view_w_px,
                                view_h_px,
                                metrics,
                            )
                            .and_then(|(maybe_pdf, _)| match maybe_pdf {
                                Some(pdf) => Ok(pdf),
                                None => engine.open(&sessions[prev].abs_path, password.as_deref()),
                            });
                        match res {
                            Ok(fresh) => {
                                let current = active_idx;
                                active_idx = prev;
                                prev_idx = Some(current);
                                doc = fresh;
                                opened_key = sessions[active_idx].source.state_key.clone();
                                opened_gen = sessions[active_idx].doc_gen;
                                sessions[active_idx].unseen_by = None;
                                rail_selected_doc = active_idx;
                                need_clear = rail_cols > 0;
                                need_draw = true;
                            }
                            Err(err) => {
                                toast = Some((
                                    format!("open failed: {err:#}"),
                                    Instant::now() + Duration::from_secs(4),
                                ));
                            }
                        }
                    }
                }
                Pending::Open(target) => {
                    let identity = target_identity(&target);
                    if let Some(index) = find_session_by_identity(&sessions, &identity) {
                        if index != active_idx {
                            prev_idx = Some(active_idx);
                            active_idx = index;
                        }
                        sessions[active_idx].unseen_by = None;
                        rail_selected_doc = active_idx;
                        need_clear = true;
                        need_draw = true;
                    } else {
                        let origin = Some(session_origin(
                            &sessions[active_idx],
                            view_w_px,
                            view_h_px,
                            metrics,
                        ));
                        let shown = crate::source::redact_url(&target);
                        match fetch_worker.submit(
                            &target,
                            &identity,
                            OpenIntent::Foreground,
                            origin,
                            OpenExtras::default(),
                            fetch_resolver.clone(),
                        ) {
                            SubmitOutcome::Queued(_) => {
                                toast = Some((
                                    format!("fetching {shown}..."),
                                    Instant::now() + Duration::from_secs(3),
                                ));
                            }
                            SubmitOutcome::AlreadyInFlight(_) => {
                                toast = Some((
                                    format!("already fetching {shown}"),
                                    Instant::now() + Duration::from_secs(3),
                                ));
                            }
                            SubmitOutcome::Busy => {
                                toast = Some((
                                    "fetch queue full (4 max)".to_string(),
                                    Instant::now() + Duration::from_secs(3),
                                ));
                            }
                        }
                        need_draw = true;
                    }
                }
                Pending::CloseActive | Pending::Close(_) => {
                    if sessions.len() <= 1 {
                        toast = Some((
                            "last open doc (press q to quit)".to_string(),
                            Instant::now() + Duration::from_secs(2),
                        ));
                    } else {
                        let index = match action {
                            Pending::Close(index) => index.min(sessions.len() - 1),
                            _ => active_idx,
                        };
                        let remaining: Vec<PathBuf> = sessions
                            .iter()
                            .enumerate()
                            .filter(|(position, _)| *position != index)
                            .map(|(_, session)| session.abs_path.clone())
                            .collect();
                        let next_active = if index < active_idx {
                            active_idx - 1
                        } else {
                            active_idx
                        }
                        .min(remaining.len() - 1);
                        let orig_next_idx = if next_active >= index {
                            next_active + 1
                        } else {
                            next_active
                        };
                        let res = sessions[orig_next_idx]
                            .ensure_loaded(
                                &engine,
                                password.as_deref(),
                                annot_dir.as_deref(),
                                view_w_px,
                                view_h_px,
                                metrics,
                            )
                            .and_then(|(maybe_pdf, _)| match maybe_pdf {
                                Some(pdf) => Ok(pdf),
                                None => engine.open(&remaining[next_active], password.as_deref()),
                            });
                        match res {
                            Ok(fresh) => {
                                let removed_key = sessions[index].source.state_key.clone();
                                close_session(&ctx, &mut sessions, &mut active_idx, index);
                                global_history.prune_closed(
                                    &removed_key,
                                    &links::session_identity(&removed_key),
                                );
                                active_idx = next_active.min(sessions.len() - 1);
                                doc = fresh;
                                opened_key = sessions[active_idx].source.state_key.clone();
                                opened_gen = sessions[active_idx].doc_gen;
                                prev_idx = None;
                                rail_selected_doc = active_idx;
                                need_clear = true;
                                need_draw = true;
                            }
                            Err(err) => {
                                toast = Some((
                                    format!("close failed: {err:#}"),
                                    Instant::now() + Duration::from_secs(4),
                                ));
                            }
                        }
                    }
                }
            }
            if let Some(ctl_server) = server.as_ref() {
                let _ = ctl_server.update_index(|entry| {
                    entry.active_title = sessions[active_idx].title();
                    entry.doc_count = sessions.len();
                });
            }
            persist_stack(&shelf_dir, &stack_key, &stack_name, &sessions, active_idx);
            let _ = shelf::record_recent(&shelf_dir, stack_entry_for(&sessions[active_idx]));
        }

        if should_quit {
            break;
        }
    }

    for session in &sessions {
        if !session.loaded {
            continue;
        }
        let (view_w, view_h) = (session.last_view.0.max(1), session.last_view.1.max(1));
        let layout = session.layout(view_w, view_h, boot);
        if let Ok(dir) = state_dir() {
            let _ = save_state(&dir, &session.source.state_key, session.doc_state(&layout));
        }
    }
    persist_stack(&shelf_dir, &stack_key, &stack_name, &sessions, active_idx);

    Ok(())
}

fn trigger_handoff(
    doc: &pdfium_render::prelude::PdfDocument<'_>,
    source_path: &Path,
    page_index: i32,
    crop: CropBox,
    cropped_w: u32,
    cropped_h: u32,
    rect: PixelRect,
) -> Result<String> {
    let img = render_region_paper_2x(doc, page_index, crop, cropped_w, cropped_h, rect)?;
    let text = extract_text_in_cropped_rect(doc, page_index, crop, cropped_w, cropped_h, rect)
        .unwrap_or_default();
    let root = handoff_root_dir()?;
    let bundle = write_handoff_bundle(&root, source_path, page_index + 1, rect, &img, &text)?;
    let copied = bundle.png_path.display().to_string();
    let mut out = io::stdout();
    copy_to_clipboard(&mut out, &copied)?;
    Ok(format!("copied {copied}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout_of(sizes: &[(u32, u32)], gap: u32, view_w: u32, view_h: u32) -> StripLayout {
        let dims = vec![(612.0, 792.0); sizes.len()];
        let crops = crate::layout::DocCrops::uniform(sizes.len(), CropBox::full());
        let measured: Vec<Option<(u32, u32)>> = sizes.iter().map(|&size| Some(size)).collect();
        StripLayout::build(
            &dims,
            &crops,
            false,
            &measured,
            view_w,
            view_h,
            FitMode::Width,
            1.0,
            gap,
            ViewMode::Continuous,
            0,
        )
    }

    #[test]
    fn scroll_step_saturates_and_turns_pages_in_single_mode() {
        let layout = layout_of(&[(600, 1000), (600, 1000)], 10, 800, 600);
        let mut doc_y = 0u64;
        assert_eq!(
            scroll_step(100, &mut doc_y, &layout, 600, ViewMode::Continuous),
            ScrollOutcome::Moved
        );
        assert_eq!(doc_y, 100);
        assert_eq!(
            scroll_step(-1000, &mut doc_y, &layout, 600, ViewMode::Continuous),
            ScrollOutcome::Moved
        );
        assert_eq!(doc_y, 0);
        assert_eq!(
            scroll_step(-10, &mut doc_y, &layout, 600, ViewMode::Continuous),
            ScrollOutcome::None
        );
        assert_eq!(
            scroll_step(10_000, &mut doc_y, &layout, 600, ViewMode::Continuous),
            ScrollOutcome::Moved
        );
        assert_eq!(doc_y, layout.total_h - 600);

        let single = layout_of(&[(600, 1000)], 0, 800, 600);
        let mut single_y = (1000 - 600) as u64;
        assert_eq!(
            scroll_step(50, &mut single_y, &single, 600, ViewMode::Single),
            ScrollOutcome::PageNext
        );
        single_y = 0;
        assert_eq!(
            scroll_step(-50, &mut single_y, &single, 600, ViewMode::Single),
            ScrollOutcome::PagePrev
        );
    }

    #[test]
    fn push_input_strips_control_chars_and_respects_limit() {
        let mut text = String::new();
        push_input(&mut text, "a\nb\tc", 10);
        assert_eq!(text, "a b c");
        push_input(&mut text, "123456789", 6);
        assert_eq!(text, "a b c1");
    }

    #[test]
    fn gap_depends_on_view_mode() {
        let metrics = TerminalMetrics {
            cols: 80,
            rows: 24,
            width_px: 800,
            height_px: 480,
            cell_w: 10,
            cell_h: 20,
        };
        assert_eq!(gap_for(metrics, ViewMode::Continuous), 10);
        assert_eq!(gap_for(metrics, ViewMode::Single), 0);
        let tiny = TerminalMetrics {
            cell_h: 4,
            ..metrics
        };
        assert_eq!(gap_for(tiny, ViewMode::Continuous), 8);
    }

    #[test]
    fn seamless_layout_has_no_gap_and_no_vertical_seam() {
        let metrics = TerminalMetrics {
            cols: 200,
            rows: 24,
            width_px: 2000,
            height_px: 480,
            cell_w: 10,
            cell_h: 20,
        };
        assert_eq!(gap_for_session(metrics, ViewMode::Continuous, true), 0);
        assert_eq!(gap_for_session(metrics, ViewMode::Continuous, false), 10);

        let crops = seamless_crops(3);
        for page in 0..3 {
            let crop = crops.for_page(page);
            assert_eq!(crop.left, 0.055);
            assert_eq!(crop.right, 0.945);
            assert_eq!(crop.top, 0.0);
            assert_eq!(crop.bottom, 1.0);
        }

        let layout = StripLayout::build(
            &[(612.0, 792.0); 3],
            &crops,
            true,
            &[None, None, None],
            600,
            800,
            FitMode::Width,
            1.0,
            0,
            ViewMode::Continuous,
            0,
        );
        assert_eq!(layout.gap, 0);
        for pair in layout.slots.windows(2) {
            assert_eq!(
                pair[0].y + pair[0].h as u64,
                pair[1].y,
                "seamless slices must stack flush"
            );
        }
    }

    #[test]
    fn selection_text_collapses_whitespace_and_signature_tracks_changes() {
        assert_eq!(collapse_selection_text("  hello\n world\t"), "hello world");
        assert_eq!(collapse_selection_text("\n\t "), "");
        let rect = NormRect {
            x0: 0.1,
            y0: 0.2,
            x1: 0.3,
            y1: 0.4,
        };
        let sel = TextSelection {
            doc_gen: 1,
            page: 0,
            rects: vec![rect],
            text: "hello".to_string(),
        };
        assert_ne!(text_selection_sig(Some(&sel)), 0);
        assert_eq!(text_selection_sig(None), 0);
        let mut other = sel.clone();
        other.text = "hello world".to_string();
        assert_ne!(
            text_selection_sig(Some(&sel)),
            text_selection_sig(Some(&other))
        );
    }

    #[test]
    fn annotation_copy_text_prefers_note_then_quote() {
        let rect = NormRect {
            x0: 0.1,
            y0: 0.1,
            x1: 0.2,
            y1: 0.2,
        };
        let mut store = AnnotationStore::new("Doc", 1);
        let both = store.add_with_rects(
            0,
            AnnotKind::Highlight,
            HighlightColor::Amber,
            rect,
            Vec::new(),
            "quote text",
            "note text",
            1,
        );
        let only_quote = store.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Mint,
            rect,
            "just quote",
            "",
            2,
        );
        let only_note = store.add(
            0,
            AnnotKind::Note,
            HighlightColor::Sky,
            rect,
            "",
            "just note",
            3,
        );
        let neither = store.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Rose,
            rect,
            "",
            "",
            4,
        );

        let text = |id| annotation_copy_text(store.get(id).expect("annot"));
        assert_eq!(text(both), "note text\n\nquote text");
        assert_eq!(text(only_quote), "just quote");
        assert_eq!(text(only_note), "just note");
        assert_eq!(text(neither), "(region)");
    }

    fn sample_rect() -> NormRect {
        NormRect {
            x0: 0.1,
            y0: 0.2,
            x1: 0.6,
            y1: 0.3,
        }
    }

    #[test]
    fn mouse_col_to_viewport_x_handles_zero_and_28_col_rail_identically() {
        let cell_w = 10u32;
        let view_w = 800u32;
        for col in [0u16, 1, 7, 40, 79] {
            let without_rail = mouse_col_to_viewport_x(col, 0, cell_w, view_w);
            assert_eq!(
                without_rail,
                Some((col as u32 * cell_w + cell_w / 2).min(view_w - 1))
            );
            assert_eq!(
                mouse_col_to_viewport_x(col + 28, 28, cell_w, view_w),
                without_rail,
                "rail offset keeps the same viewport column for col {col}"
            );
        }
        assert_eq!(mouse_col_to_viewport_x(27, 28, cell_w, view_w), None);
        assert_eq!(mouse_col_to_viewport_x(28, 28, cell_w, view_w), Some(5));
        assert_eq!(mouse_col_to_viewport_x(0, 0, cell_w, 0), Some(0));
        assert_eq!(mouse_col_to_viewport_x(200, 0, cell_w, view_w), Some(799));
    }

    #[test]
    fn annotation_overlays_distinguish_human_solid_and_agent_dashed_hollow() {
        let rect = sample_rect();
        let mut human = AnnotationStore::new("Doc", 1);
        human.add_styled(
            0,
            AnnotKind::Highlight,
            AnnotStyle::Highlight,
            HighlightColor::Amber,
            rect,
            Vec::new(),
            "quote",
            "",
            HUMAN_LAYER,
            None,
            1,
        );
        human.add_styled(
            0,
            AnnotKind::Highlight,
            AnnotStyle::Underline,
            HighlightColor::Mint,
            rect,
            Vec::new(),
            "quote",
            "",
            HUMAN_LAYER,
            None,
            2,
        );
        human.add_styled(
            0,
            AnnotKind::Note,
            AnnotStyle::Highlight,
            HighlightColor::Sky,
            rect,
            Vec::new(),
            "quote",
            "note",
            HUMAN_LAYER,
            None,
            3,
        );

        let mut agent = AnnotationStore::new("Doc", 1);
        agent.add_styled(
            0,
            AnnotKind::Highlight,
            AnnotStyle::Highlight,
            HighlightColor::Rose,
            rect,
            Vec::new(),
            "quote",
            "",
            "fx",
            Some("batch-1"),
            4,
        );
        agent.add_styled(
            0,
            AnnotKind::Highlight,
            AnnotStyle::Underline,
            HighlightColor::Rose,
            rect,
            Vec::new(),
            "quote",
            "",
            "fx",
            Some("batch-1"),
            5,
        );
        agent.add_styled(
            0,
            AnnotKind::Note,
            AnnotStyle::Highlight,
            HighlightColor::Rose,
            rect,
            Vec::new(),
            "quote",
            "note",
            "fx",
            Some("batch-1"),
            6,
        );
        agent.add_styled(
            0,
            AnnotKind::Note,
            AnnotStyle::Underline,
            HighlightColor::Rose,
            rect,
            Vec::new(),
            "quote",
            "caveat",
            "fx",
            Some("batch-1"),
            7,
        );
        let agents = vec![("fx".to_string(), agent)];

        let overlays = page_overlays(0, &human, &agents, 8, 4, false);
        assert_eq!(overlays.len(), 10, "{overlays:?}");

        let human_highlight = &overlays[0];
        assert_eq!(human_highlight.base.fill_pct, HUMAN_FILL_PCT);
        assert_eq!(human_highlight.underline_px, 0);
        assert!(!human_highlight.dashed);

        let human_underline = &overlays[1];
        assert_eq!(human_underline.base.fill_pct, 0);
        assert_eq!(human_underline.underline_px, 4);
        assert!(!human_underline.dashed, "human underline stays solid");

        let human_note_stroke = &overlays[2];
        assert_eq!(
            human_note_stroke.base.fill_pct, HUMAN_FILL_PCT,
            "note stroke follows annot.style, not the note kind"
        );
        let human_note_badge = &overlays[3];
        assert_eq!(human_note_badge.base.badge_px, 8);
        assert_eq!(human_note_badge.base.fill_pct, 0);
        assert!(
            !human_note_badge.hollow_badge,
            "human notes keep a filled badge"
        );

        let agent_highlight = &overlays[4];
        assert_eq!(agent_highlight.base.fill_pct, AGENT_FILL_PCT);
        assert_eq!(agent_highlight.underline_px, 0);
        assert!(!agent_highlight.hollow_badge);

        let agent_underline = &overlays[5];
        assert_eq!(agent_underline.base.fill_pct, 0);
        assert_eq!(agent_underline.underline_px, 4);
        assert!(agent_underline.dashed, "agent underline is dashed");

        let agent_note_stroke = &overlays[6];
        assert_eq!(agent_note_stroke.base.fill_pct, AGENT_FILL_PCT);
        let agent_note_badge = &overlays[7];
        assert_eq!(agent_note_badge.base.badge_px, 8);
        assert!(
            agent_note_badge.hollow_badge,
            "agent notes use a hollow badge ring"
        );

        let underlined_note_stroke = &overlays[8];
        assert_eq!(
            underlined_note_stroke.underline_px, 4,
            "--style underline --note draws the stroke"
        );
        assert!(underlined_note_stroke.dashed);
        assert_eq!(underlined_note_stroke.base.fill_pct, 0);
        let underlined_note_badge = &overlays[9];
        assert_eq!(underlined_note_badge.base.badge_px, 8);
        assert!(
            underlined_note_badge.hollow_badge,
            "--style underline --note still draws the hollow badge"
        );
        assert_eq!(underlined_note_badge.base.fill_pct, 0);
        assert_eq!(underlined_note_badge.base.rect, rect);
    }

    #[test]
    fn annotation_overlays_hide_agent_layer_when_agent_hidden() {
        let rect = sample_rect();
        let mut human = AnnotationStore::new("Doc", 1);
        human.add_styled(
            0,
            AnnotKind::Highlight,
            AnnotStyle::Highlight,
            HighlightColor::Amber,
            rect,
            Vec::new(),
            "quote",
            "",
            HUMAN_LAYER,
            None,
            1,
        );
        let mut agent = AnnotationStore::new("Doc", 1);
        agent.add_styled(
            0,
            AnnotKind::Note,
            AnnotStyle::Highlight,
            HighlightColor::Rose,
            rect,
            Vec::new(),
            "quote",
            "note",
            "fx",
            None,
            2,
        );
        let agents = vec![("fx".to_string(), agent)];

        let visible = page_overlays(0, &human, &agents, 8, 4, false);
        assert_eq!(visible.len(), 3, "note stroke plus hollow badge");

        let hidden = page_overlays(0, &human, &agents, 8, 4, true);
        assert_eq!(hidden.len(), 1, "agent layer is dropped when hidden");
        assert!(hidden.iter().all(|overlay| !overlay.hollow_badge));
        assert_eq!(hidden[0].base.fill_pct, HUMAN_FILL_PCT);
    }

    #[test]
    fn current_origin_maps_crop_offset_into_page_space() {
        let layout = layout_of(&[(600, 1000)], 0, 800, 600);
        let slot = layout.slots[0];
        let crop = CropBox {
            left: 0.0,
            top: 0.2,
            right: 1.0,
            bottom: 0.9,
        };
        let doc_y = slot.y + slot.h as u64 / 2;
        let origin = current_origin("arxiv:1706.03762v7", &layout, doc_y, crop);
        assert_eq!(origin.state_key, "arxiv:1706.03762v7");
        assert_eq!(origin.page, 0);
        assert!(
            (origin.norm_y - 0.55).abs() < 0.01,
            "unexpected norm_y {}",
            origin.norm_y
        );

        let clamped = current_origin("doc", &layout, 0, CropBox::full());
        assert!((0.0..=1.0).contains(&clamped.norm_y), "{}", clamped.norm_y);
    }

    #[test]
    fn back_step_prefers_cross_doc_then_local() {
        let mut global = GlobalHistory::default();
        global.push(HistoryEntry {
            from: GlobalJump {
                state_key: "attention".to_string(),
                page: 2,
                norm_y: 0.5,
            },
            to_identity: "bahdanau".to_string(),
            to_local_depth: 0,
        });
        assert!(matches!(
            back_step("bahdanau", 0, &mut global),
            BackStep::CrossDoc(_)
        ));
        assert!(global.is_empty());
        assert!(matches!(
            back_step("bahdanau", 1, &mut global),
            BackStep::Local
        ));
        assert!(matches!(
            back_step("bahdanau", 0, &mut global),
            BackStep::None
        ));
    }

    #[test]
    fn target_identity_normalizes_links_and_paths() {
        assert_eq!(
            target_identity("https://arxiv.org/abs/1706.03762v7"),
            "arxiv:1706.03762"
        );
        assert_eq!(target_identity("1706.03762"), "arxiv:1706.03762");
        assert_eq!(
            target_identity("https://example.com/notes#frag"),
            "url:https://example.com/notes"
        );
        assert_eq!(target_identity("notes/paper.pdf"), "notes/paper.pdf");
    }

    #[test]
    fn instant_target_accepts_local_pdfs_only() {
        let dir = std::env::temp_dir().join(format!("hoja-reader-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("temp dir");
        let pdf = dir.join("sample.pdf");
        fs::write(&pdf, b"%PDF-1.7\n1 0 obj\n").expect("write pdf");
        assert!(is_instant_target(pdf.to_string_lossy().as_ref()));

        let markdown = dir.join("notes.md");
        fs::write(&markdown, b"# hi").expect("write md");
        assert!(!is_instant_target(markdown.to_string_lossy().as_ref()));
        assert!(!is_instant_target("https://example.com/paper.pdf"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn visible_link_hints_labels_fixture_links() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/1706.03762.pdf");
        if !fixture.is_file() {
            return;
        }
        let Ok(engine) = PdfEngine::load() else {
            return;
        };
        let Ok(doc) = engine.open(&fixture, None) else {
            return;
        };
        let dims = page_dimensions_pt(&doc);
        let crops = DocCrops::uniform(dims.len(), CropBox::full());
        let measured: Vec<Option<(u32, u32)>> = vec![None; dims.len()];
        let metrics = TerminalMetrics {
            cols: 90,
            rows: 40,
            width_px: 900,
            height_px: 1600,
            cell_w: 10,
            cell_h: 40,
        };
        let layout = StripLayout::build(
            &dims,
            &crops,
            false,
            &measured,
            900,
            1600,
            FitMode::Width,
            1.0,
            gap_for(metrics, ViewMode::Continuous),
            ViewMode::Continuous,
            0,
        );
        let mut cache: HashMap<(u32, usize), Vec<PageLink>> = HashMap::new();
        let hints = visible_link_hints(
            &layout,
            &doc,
            1,
            &mut cache,
            &|_| CropBox::full(),
            0,
            0,
            900,
            1600,
        );
        assert!(!hints.is_empty(), "fixture page 1 exposes links");
        assert!(hints.len() <= hints::MAX_HINTS);
        assert!(hints.iter().all(|hint| !hint.label.is_empty()));
        let mut labels: Vec<&str> = hints.iter().map(|hint| hint.label.as_str()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), hints.len(), "hint labels are unique");
    }

    #[test]
    fn link_hints_signature_changes_with_typed_prefix() {
        let hint = VisibleHint {
            label: "as".to_string(),
            page: 0,
            rect: NormRect {
                x0: 0.1,
                y0: 0.1,
                x1: 0.2,
                y1: 0.2,
            },
            class: LinkClass::InHoja,
            action: LinkAction::Jump {
                page: 0,
                norm_y: 0.0,
            },
        };
        let idle = link_hints_signature(&Mode::Reading);
        assert_eq!(idle, 0);

        let empty = link_hints_signature(&Mode::LinkHints {
            typed: String::new(),
            hints: vec![hint.clone()],
            anchor: (1, 0, 0, 800, 600),
        });
        let typed = link_hints_signature(&Mode::LinkHints {
            typed: "a".to_string(),
            hints: vec![hint],
            anchor: (1, 0, 0, 800, 600),
        });
        assert_ne!(idle, empty);
        assert_ne!(empty, typed);
    }

    #[test]
    fn trim_search_json_drops_tail_hits_and_sets_truncated() {
        let snippet = "x".repeat(400);
        let hits: Vec<serde_json::Value> = (0..400)
            .map(|index| {
                serde_json::json!({
                    "index": 1,
                    "state_key": "arxiv:1706.03762",
                    "display_title": "Attention Is All You Need",
                    "page_1": index + 1,
                    "y": 0.25,
                    "snippet": snippet,
                })
            })
            .collect();
        let mut payload = serde_json::json!({
            "query": "attention",
            "hits": hits,
            "truncated": false,
            "searched_docs": 1,
            "skipped_docs": 0,
        });
        assert!(serde_json::to_vec(&payload).expect("encode").len() > 60_000);

        assert!(trim_search_json(&mut payload, 60_000));
        assert!(serde_json::to_vec(&payload).expect("encode").len() <= 60_000);
        assert_eq!(
            payload.get("truncated"),
            Some(&serde_json::Value::Bool(true))
        );
        assert!(!payload["hits"].as_array().expect("hits array").is_empty());

        let mut small = serde_json::json!({"hits": [], "truncated": false});
        assert!(!trim_search_json(&mut small, 60_000));

        let mut no_hits = serde_json::json!({"query": "x".repeat(70_000)});
        assert!(!trim_search_json(&mut no_hits, 60_000));

        let mut drops_everything = serde_json::json!({
            "hits": [{"snippet": snippet}],
            "blob": "y".repeat(70_000),
        });
        assert!(trim_search_json(&mut drops_everything, 60_000));
        assert!(
            drops_everything["hits"]
                .as_array()
                .expect("hits")
                .is_empty()
        );
        assert_eq!(
            drops_everything.get("truncated"),
            Some(&serde_json::Value::Bool(true))
        );
    }

    fn stack_session(
        path: &Path,
        title: &str,
        doc_gen: u32,
        metrics: TerminalMetrics,
    ) -> DocSession {
        let source = ResolvedSource {
            pdf_path: path.to_path_buf(),
            watch_path: None,
            kind: crate::compile::SourceKind::Pdf,
            display_title: title.to_string(),
            state_key: format!("url:{title}"),
        };
        DocSession::placeholder(source, false, false, doc_gen, 900, 1600, metrics)
    }

    #[test]
    fn stack_search_searches_active_doc_first_and_respects_budget() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/1706.03762.pdf");
        if !fixture.is_file() {
            return;
        }
        let Ok(engine) = PdfEngine::load() else {
            return;
        };
        let metrics = TerminalMetrics {
            cols: 90,
            rows: 40,
            width_px: 900,
            height_px: 1600,
            cell_w: 10,
            cell_h: 40,
        };
        let sessions = vec![
            stack_session(&fixture, "Doc Alpha", 1, metrics),
            stack_session(&fixture, "Doc Beta", 2, metrics),
        ];

        let result = stack_search(
            &engine,
            None,
            &sessions,
            1,
            "attention",
            4,
            2,
            Instant::now() + Duration::from_secs(30),
        );
        assert_eq!(result.searched, 2);
        assert_eq!(result.skipped, 0);
        assert!(result.hits.len() <= 4);
        if let Some(first) = result.hits.first() {
            assert_eq!(first.doc, 1, "active doc is searched first");
        }
        for hit in &result.hits {
            assert!(hit.doc < sessions.len());
            assert_eq!(hit.title, sessions[hit.doc].title());
            assert_eq!(hit.state_key, sessions[hit.doc].source.state_key);
            assert!((0.0..=1.0).contains(&hit.norm_y));
            assert!(hit.page < 1000);
        }
        assert!(result.hits.iter().filter(|hit| hit.doc == 1).count() <= 2);

        let past = stack_search(
            &engine,
            None,
            &sessions,
            1,
            "attention",
            4,
            2,
            Instant::now() - Duration::from_millis(1),
        );
        assert!(past.hits.is_empty());
        assert!(past.truncated);
        assert_eq!(past.searched, 0);
        assert_eq!(past.skipped, sessions.len());

        let blank = stack_search(
            &engine,
            None,
            &sessions,
            1,
            "   ",
            4,
            2,
            Instant::now() + Duration::from_secs(1),
        );
        assert!(blank.hits.is_empty());
        assert!(!blank.truncated);
        assert_eq!(blank.searched, 0);
    }

    #[test]
    fn spread_gate_requires_continuous_and_wide_terminal() {
        assert_eq!(
            effective_spread_for(SpreadMode::Dual, ViewMode::Continuous, SPREAD_MIN_COLS),
            SpreadMode::Dual
        );
        assert_eq!(
            effective_spread_for(SpreadMode::Dual, ViewMode::Continuous, SPREAD_MIN_COLS - 1),
            SpreadMode::Single
        );
        assert_eq!(
            effective_spread_for(SpreadMode::Dual, ViewMode::Single, 200),
            SpreadMode::Single
        );
        assert_eq!(
            effective_spread_for(SpreadMode::Single, ViewMode::Continuous, 200),
            SpreadMode::Single
        );

        let metrics = TerminalMetrics {
            cols: 160,
            rows: 40,
            width_px: 1600,
            height_px: 1600,
            cell_w: 10,
            cell_h: 40,
        };
        assert_eq!(spread_gutter_for(metrics, SpreadMode::Dual), 20);
        assert_eq!(spread_gutter_for(metrics, SpreadMode::Single), 0);
    }

    #[test]
    fn dual_spread_renders_at_page_view_width() {
        let dims = vec![(612.0, 792.0); 4];
        let crops = DocCrops::uniform(4, CropBox::full());
        let measured = vec![None; 4];
        let single = StripLayout::build(
            &dims,
            &crops,
            false,
            &measured,
            1600,
            1200,
            FitMode::Width,
            1.0,
            8,
            ViewMode::Continuous,
            0,
        );
        let dual = StripLayout::build_spread(
            &dims,
            &crops,
            false,
            &measured,
            1600,
            1200,
            FitMode::Width,
            1.0,
            8,
            ViewMode::Continuous,
            0,
            SpreadMode::Dual,
            20,
        );

        assert_eq!(single.page_view_w, 1600);
        assert_eq!(dual.page_view_w, (1600 - 20) / 2);
        assert_eq!(dual.spread, SpreadMode::Dual);
        assert_eq!(dual.slots[0].y, dual.slots[1].y);
        assert_ne!(dual.slots[0].x, dual.slots[1].x);
        for slot in dual.slots.iter().take(2) {
            assert!(slot.w <= dual.page_view_w);
        }
    }

    #[test]
    fn full_norm_y_survives_crop_round_trip() {
        let crop = CropBox {
            left: 0.0,
            top: 0.10,
            right: 1.0,
            bottom: 0.90,
        };
        for frac in [0.0f32, 0.1, 0.25, 0.5, 0.75, 0.9, 1.0] {
            let full = crop_frac_to_full_norm_y(frac, &crop);
            let back = full_norm_y_to_crop_frac(full, &crop);
            assert!(
                (back - frac).abs() < 1e-4,
                "frac {frac} -> full {full} -> {back}"
            );
            assert!((0.0..=1.0).contains(&full));
        }
        assert_eq!(full_norm_y_to_crop_frac(0.0, &crop), 0.0);
        assert_eq!(full_norm_y_to_crop_frac(1.0, &crop), 1.0);
        assert!((crop_frac_to_full_norm_y(0.5, &crop) - 0.5).abs() < 1e-6);
        assert!((crop_frac_to_full_norm_y(0.0, &crop) - 0.10).abs() < 1e-6);
        assert!((crop_frac_to_full_norm_y(1.0, &crop) - 0.90).abs() < 1e-6);
    }

    #[test]
    fn link_rect_in_crop_rejects_cropped_out_and_zero_area_rects() {
        let crop = CropBox {
            left: 0.1,
            top: 0.1,
            right: 0.9,
            bottom: 0.9,
        };
        let visible = NormRect {
            x0: 0.2,
            y0: 0.2,
            x1: 0.5,
            y1: 0.5,
        };
        let (x0, y0, x1, y1) =
            link_rect_in_crop(visible, crop, 400, 600).expect("visible link survives the crop");
        assert!(x1 > x0 && y1 > y0, "positive cropped pixel area");

        for outside in [
            NormRect {
                x0: 0.2,
                y0: 0.0,
                x1: 0.5,
                y1: 0.05,
            },
            NormRect {
                x0: 0.2,
                y0: 0.95,
                x1: 0.5,
                y1: 1.0,
            },
            NormRect {
                x0: 0.0,
                y0: 0.2,
                x1: 0.05,
                y1: 0.5,
            },
            NormRect {
                x0: 0.95,
                y0: 0.2,
                x1: 1.0,
                y1: 0.5,
            },
            NormRect {
                x0: 0.0,
                y0: 0.0,
                x1: 0.0,
                y1: 0.0,
            },
            NormRect {
                x0: 0.95,
                y0: 0.95,
                x1: 0.95,
                y1: 0.95,
            },
            NormRect {
                x0: 0.9,
                y0: 0.2,
                x1: 0.95,
                y1: 0.5,
            },
        ] {
            assert!(
                link_rect_in_crop(outside, crop, 400, 600).is_none(),
                "{outside:?} must not produce a hint"
            );
        }
    }
}
