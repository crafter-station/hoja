use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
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

use crate::annotations::{self, AnnotKind, Annotation, AnnotationStore};
use crate::compile::{SourceKind, compile_markdown, compile_tex};
use crate::doc::{
    LinkTarget, OutlineEntry, PdfEngine, RenderedPage, SearchHit, bounding_norm_rect,
    compute_doc_crops, extract_outline, extract_text_in_cropped_rect, link_target_at_cropped_pixel,
    page_dimensions_pt, render_page_fitted, render_region_paper_2x, search_document,
    select_text_between_cropped_pixels,
};
use crate::handoff::{copy_to_clipboard, handoff_root_dir, write_handoff_bundle};
use crate::kitty::{TerminalMetrics, clear_all_images, delete_image, present_rgba_direct};
use crate::layout::{CropBox, FitMode, NormRect};
use crate::modes::{HighlightColor, ToolMode, ViewMode};
use crate::opener::open_external_url;
use crate::recolor::{InkMode, PixelRect, recolor_page_rgba};
use crate::scroll::{
    Overlay, PageCache, RenderKey, ScrollAnchor, StripLayout, composite_viewport, strip_colors,
};
use crate::source::ResolvedSource;
use crate::state::{DocState, load_state, save_state, state_dir};
use crate::term_text;
use crate::theme::{Rgb, Theme, ThemeSource, probe_theme};
use crate::ui::{
    AnnotCard, ListRow, StatusModel, draw_annot_card, draw_help_overlay, draw_list_modal,
    draw_status_bar, help_max_scroll,
};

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
        page: i32,
        rect: NormRect,
        rects: Vec<NormRect>,
        quote: String,
    },
    Edit {
        id: u64,
    },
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
    Annotations {
        filter: String,
        filtering: bool,
        selected: usize,
        confirm_delete: Option<u64>,
    },
    AnnotView {
        id: u64,
    },
}

struct DragState {
    page: usize,
    start_doc: (u32, u64),
    cur_doc: (u32, u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrollOutcome {
    Moved,
    PageNext,
    PagePrev,
    None,
}

fn gap_for(metrics: TerminalMetrics, mode: ViewMode) -> u32 {
    match mode {
        ViewMode::Continuous => (metrics.cell_h / 2).max(8),
        ViewMode::Single => 0,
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

fn annotation_overlays<'a>(
    page: usize,
    annots: impl Iterator<Item = &'a Annotation>,
    badge: u32,
) -> Vec<Overlay> {
    let mut overlays = Vec::new();
    for annot in annots {
        let color = annot.highlight_color().rgb();
        match annot.kind {
            AnnotKind::Highlight => {
                for rect in annot.norm_rects() {
                    overlays.push(Overlay {
                        page,
                        rect,
                        color,
                        fill_pct: 28,
                        border_px: 0,
                        badge_px: 0,
                    });
                }
            }
            AnnotKind::Note => {
                let multi_line = !annot.rects.is_empty();
                if multi_line {
                    for rect in annot.norm_rects() {
                        overlays.push(Overlay {
                            page,
                            rect,
                            color,
                            fill_pct: 14,
                            border_px: 0,
                            badge_px: 0,
                        });
                    }
                }
                if let Some(anchor) = annot.norm_rect() {
                    let badge_only = multi_line || anchor.is_point();
                    let (fill_pct, border_px) = if badge_only { (0, 0) } else { (14, 1) };
                    overlays.push(Overlay {
                        page,
                        rect: anchor,
                        color,
                        fill_pct,
                        border_px,
                        badge_px: badge,
                    });
                }
            }
        }
    }
    overlays
}

fn key_is(key: &KeyEvent, code: KeyCode) -> bool {
    key.code == code
}

pub fn run_reader(
    source: &ResolvedSource,
    start_paper_mode: bool,
    watch: bool,
    password: Option<String>,
) -> Result<()> {
    let engine = PdfEngine::load()?;
    let mut doc = engine.open(&source.pdf_path, password.as_deref())?;
    let mut total_pages = doc.pages().len();
    if total_pages == 0 {
        anyhow::bail!("PDF has 0 pages");
    }

    let mut abs_path = source.pdf_path.clone();
    let title = term_text::sanitize(&source.display_title, 120);
    let mut dims = page_dimensions_pt(&doc);
    let mut crops = compute_doc_crops(&doc);
    let mut outline = extract_outline(&doc);
    let mut theme = probe_theme(Duration::from_millis(150));

    let saved = state_dir()
        .ok()
        .and_then(|dir| load_state(&dir, &source.state_key))
        .unwrap_or_default();

    let annot_dir = annotations::annotations_dir().ok();
    let (mut store, annot_warn) = annot_dir
        .as_deref()
        .map(|dir| annotations::load(dir, &source.state_key))
        .unwrap_or_else(|| (AnnotationStore::new(&title, total_pages), None));
    store.title = term_text::sanitize(&title, 120);
    store.page_count = total_pages;
    let annot_key = source.state_key.clone();
    let persist = |store: &mut AnnotationStore| -> Result<()> {
        match annot_dir.as_deref() {
            Some(dir) => annotations::save(dir, &annot_key, store),
            None => Ok(()),
        }
    };

    let mut view_mode = saved.view_mode;
    let mut single_page = saved.page_index.clamp(0, total_pages - 1) as usize;
    let mut tool = ToolMode::Snip;
    let mut color = HighlightColor::Amber;
    let mut ink_mode = if start_paper_mode {
        InkMode::Paper
    } else {
        saved.ink_mode
    };
    let mut fit_mode = saved.fit_mode;
    let mut crop_enabled = saved.crop_enabled;
    let mut zoom = saved.zoom;
    let mut measured: Vec<Option<(u32, u32)>> = vec![None; total_pages as usize];
    let mut cache = PageCache::new(5, 192 * 1024 * 1024);
    let mut doc_gen: u32 = 0;
    let mut scroll_x: u32 = 0;

    let boot = TerminalMetrics::query();
    let boot_canvas_rows = boot.rows.saturating_sub(1).max(1);
    let boot_view_w = (boot.cols as u32 * boot.cell_w).max(1);
    let boot_view_h = (boot_canvas_rows as u32 * boot.cell_h).max(1);
    let mut layout = StripLayout::build(
        &dims,
        &crops,
        crop_enabled,
        &measured,
        boot_view_w,
        boot_view_h,
        fit_mode,
        zoom,
        gap_for(boot, view_mode),
        view_mode,
        single_page,
    );

    let saved_page = (saved.page_index.clamp(0, total_pages - 1)) as usize;
    let saved_frac = match saved.page_frac {
        Some(frac) => frac.clamp(0.0, 0.9999),
        None => {
            let slot_h = layout
                .slot_for_page(saved_page)
                .and_then(|si| layout.slots.get(si))
                .map(|slot| slot.h)
                .unwrap_or(1)
                .max(1);
            (saved.scroll_y as f32 / slot_h as f32).clamp(0.0, 0.9999)
        }
    };
    let mut doc_y = layout
        .doc_y_for_top(ScrollAnchor {
            page: saved_page,
            frac: saved_frac,
        })
        .min(layout.max_scroll_y(boot_view_h));

    let mut mode = Mode::Reading;
    let mut search_query = String::new();
    let mut search_hits: Vec<SearchHit> = Vec::new();
    let mut active_hit: usize = 0;
    let mut jump_stack: Vec<ScrollAnchor> = Vec::new();
    let mut undo_annot: Option<Annotation> = None;
    let mut drag: Option<DragState> = None;
    let mut view_buf: Vec<u8> = Vec::new();
    let mut last_scroll_dir: i8 = 1;
    let mut toast: Option<(String, Instant)> =
        annot_warn.map(|msg| (msg, Instant::now() + Duration::from_secs(5)));
    let mut need_clear = true;
    let mut need_draw = true;
    let mut shown_id: Option<u32> = None;
    let mut next_id: u32 = 1;
    let mut last_view: (u32, u32, u16, u16) =
        (boot_view_w, boot_view_h, boot.cols, boot_canvas_rows);
    let mut scroll_delta_ticks: i32 = 0;
    let mut should_quit = false;
    let mut last_mtime = if watch {
        source.watch_path.as_deref().and_then(file_mtime)
    } else {
        None
    };
    let mut last_watch_poll = Instant::now();

    let _guard = TerminalGuard::enter()?;

    loop {
        let metrics = TerminalMetrics::query();
        let canvas_rows = metrics.rows.saturating_sub(1).max(1);
        let view_w_px = (metrics.cols as u32 * metrics.cell_w).max(1);
        let view_h_px = (canvas_rows as u32 * metrics.cell_h).max(1);
        let wheel_step = (metrics.cell_h * 3).max(24) as u64;
        let key_step = (metrics.cell_h * 4).max(32) as u64;
        let half_y = (view_h_px as u64 / 2).max(key_step);
        let step_x = (metrics.cell_w * 8).max(32);
        zoom = (zoom * 1000.0).round() / 1000.0;

        macro_rules! rebuild_layout {
            () => {
                StripLayout::build(
                    &dims,
                    &crops,
                    crop_enabled,
                    &measured,
                    view_w_px,
                    view_h_px,
                    fit_mode,
                    zoom,
                    gap_for(metrics, view_mode),
                    view_mode,
                    single_page,
                )
            };
        }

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

        if watch
            && last_watch_poll.elapsed() >= Duration::from_millis(350)
            && let Some(watch_path) = source.watch_path.as_deref()
        {
            last_watch_poll = Instant::now();
            let current_mtime = file_mtime(watch_path);
            if current_mtime.is_some() && current_mtime != last_mtime {
                last_mtime = current_mtime;
                let compiled = match source.kind {
                    SourceKind::Pdf => Ok(watch_path.to_path_buf()),
                    SourceKind::Tex => compile_tex(watch_path),
                    SourceKind::Markdown => compile_markdown(watch_path),
                };
                match compiled
                    .and_then(|pdf| engine.open(&pdf, password.as_deref()).map(|d| (pdf, d)))
                {
                    Ok((pdf_path, new_doc)) => {
                        let new_total = new_doc.pages().len();
                        if new_total > 0 {
                            let anchor = layout.top_anchor(doc_y);
                            doc = new_doc;
                            total_pages = new_total;
                            abs_path = pdf_path;
                            doc_gen = doc_gen.wrapping_add(1);
                            dims = page_dimensions_pt(&doc);
                            crops = compute_doc_crops(&doc);
                            outline = extract_outline(&doc);
                            measured = vec![None; total_pages as usize];
                            cache.clear();
                            drag = None;
                            store.page_count = total_pages;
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
                                active_hit = active_hit.min(search_hits.len().saturating_sub(1));
                            }
                            last_view = (view_w_px, view_h_px, metrics.cols, canvas_rows);
                            toast = Some((
                                "reloaded".to_string(),
                                Instant::now() + Duration::from_secs(2),
                            ));
                            need_clear = true;
                            need_draw = true;
                        }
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

        if let Mode::AnnotView { id } = &mode
            && store.get(*id).is_none()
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
                confirm_delete,
            } => {
                if need_draw {
                    let matches = store.filtered(filter);
                    let rows: Vec<ListRow> = matches
                        .iter()
                        .map(|annot| {
                            let badge = match annot.kind {
                                AnnotKind::Note => "NOTE",
                                AnnotKind::Highlight => "HL",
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
                            ListRow {
                                left,
                                right: format!("p {}", annot.page + 1),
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
                        " Annotations ({}/{}) {}{}",
                        rows.len(),
                        store.items.len(),
                        filter_bit,
                        confirm_bit
                    );
                    let base_footer = if *filtering {
                        " type to filter · Enter done · Esc clear "
                    } else {
                        " Enter jump · e edit · dd delete · u undo · y export md · / filter · Esc close "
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
            Mode::AnnotView { id } => {
                if need_draw && let Some(annot) = store.get(*id) {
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
                    let mut out = io::stdout();
                    out.write_all(b"\x1b[?2026h")?;
                    if let Some(old) = shown_id.take() {
                        delete_image(&mut out, old)?;
                    }
                    draw_annot_card(&mut out, metrics, theme, &card)?;
                    out.write_all(b"\x1b[?2026l")?;
                    out.flush()?;
                    need_draw = false;
                }
            }
            Mode::Reading | Mode::SearchInput { .. } | Mode::NoteInput { .. } => {
                if need_draw {
                    let mut pinned: Vec<usize> = Vec::new();
                    for _pass in 0..2 {
                        let vis = layout.visible(doc_y, view_h_px);
                        pinned = vis
                            .filter_map(|si| layout.slots.get(si).map(|slot| slot.page))
                            .collect();
                        let mut changed = false;
                        for &page in &pinned {
                            let crop = active_crop(page);
                            let key = render_key(
                                page, view_w_px, view_h_px, fit_mode, zoom, crop, ink_mode, theme,
                                doc_gen,
                            );
                            let size = if let Some(rendered) = cache.peek(&key) {
                                Some((rendered.width, rendered.height))
                            } else {
                                let rendered = render_page_for_cache(
                                    &doc, page, view_w_px, view_h_px, crop, fit_mode, zoom,
                                    ink_mode, theme,
                                );
                                let size = rendered.as_ref().map(|r| (r.width, r.height));
                                if let Some(rendered) = rendered {
                                    cache.insert(key, rendered, &pinned);
                                }
                                size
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
                    }
                    for &page in &pinned {
                        let crop = active_crop(page);
                        let key = render_key(
                            page, view_w_px, view_h_px, fit_mode, zoom, crop, ink_mode, theme,
                            doc_gen,
                        );
                        cache.touch(&key);
                    }

                    let mut overlays: Vec<Overlay> = Vec::new();
                    let badge = ((metrics.cell_w * 4) / 5).max(8);
                    for &page in &pinned {
                        overlays.extend(annotation_overlays(
                            page,
                            store.on_page(page as i32),
                            badge,
                        ));
                    }
                    for (idx, hit) in search_hits.iter().enumerate() {
                        let page = hit.page_index.max(0) as usize;
                        if !pinned.contains(&page) {
                            continue;
                        }
                        let is_active = idx == active_hit;
                        overlays.push(Overlay {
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
                        });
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
                            ToolMode::Highlight | ToolMode::Note => color.rgb(),
                        };
                        let selection = match tool {
                            ToolMode::Snip => None,
                            ToolMode::Highlight | ToolMode::Note => {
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
                                let fill_pct = if tool == ToolMode::Highlight { 32 } else { 20 };
                                for rect in sel.rects {
                                    overlays.push(Overlay {
                                        page: state.page,
                                        rect,
                                        color: drag_color,
                                        fill_pct,
                                        border_px: 0,
                                        badge_px: 0,
                                    });
                                }
                            }
                            None => {
                                overlays.push(Overlay {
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
                                });
                            }
                        }
                    }

                    let colors = strip_colors(theme, ink_mode);
                    let page_px = |page: usize| -> Option<&RenderedPage> {
                        let crop = active_crop(page);
                        cache.peek(&render_key(
                            page, view_w_px, view_h_px, fit_mode, zoom, crop, ink_mode, theme,
                            doc_gen,
                        ))
                    };
                    composite_viewport(
                        &mut view_buf,
                        view_w_px,
                        view_h_px,
                        &layout,
                        doc_y,
                        scroll_x,
                        &page_px,
                        &active_crop,
                        colors,
                        &overlays,
                    );

                    let mut out = io::stdout();
                    out.write_all(b"\x1b[?2026h")?;
                    if need_clear {
                        execute!(out, MoveTo(0, 0), Clear(ClearType::All))?;
                        need_clear = false;
                    }
                    let id = next_id;
                    next_id = next_id.wrapping_add(1).max(1);
                    present_rgba_direct(
                        &mut out,
                        id,
                        &view_buf,
                        view_w_px,
                        view_h_px,
                        0,
                        0,
                        metrics.cols,
                        canvas_rows,
                    )?;
                    if let Some(prev) = shown_id
                        && prev != id
                    {
                        delete_image(&mut out, prev)?;
                    }
                    shown_id = Some(id);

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
                    let prompt = match &mode {
                        Mode::SearchInput { .. } | Mode::NoteInput { .. } => {
                            Some((prompt_label, prompt_text))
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
                    draw_status_bar(&mut out, metrics, &status, theme)?;
                    out.write_all(b"\x1b[?2026l")?;
                    out.flush()?;
                    need_draw = false;

                    if !event::poll(Duration::ZERO)? && pinned.len() < cache.cap() {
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
                                candidate, view_w_px, view_h_px, fit_mode, zoom, crop, ink_mode,
                                theme, doc_gen,
                            );
                            if cache.contains(&key) {
                                continue;
                            }
                            if let Some(rendered) = render_page_for_cache(
                                &doc, candidate, view_w_px, view_h_px, crop, fit_mode, zoom,
                                ink_mode, theme,
                            ) && cache.can_insert_without_evicting(rendered.rgba.len(), &pinned)
                            {
                                cache.insert(key, rendered, &pinned);
                            }
                            break;
                        }
                    }
                }
            }
        }

        let idle_wait = if need_draw {
            Duration::ZERO
        } else {
            Duration::from_millis(50)
        };
        let mut processed = 0;
        while processed < 16
            && event::poll(if processed == 0 {
                idle_wait
            } else {
                Duration::ZERO
            })?
        {
            processed += 1;
            match event::read()? {
                Event::Key(key)
                    if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) =>
                {
                    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
                    drag = None;
                    let mut next_mode: Option<Mode> = None;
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
                                match target {
                                    NoteTarget::New {
                                        page,
                                        rect,
                                        rects,
                                        quote,
                                    } => {
                                        if body.is_empty() {
                                            toast = Some((
                                                "note cancelled".to_string(),
                                                Instant::now() + Duration::from_secs(2),
                                            ));
                                        } else {
                                            let snapshot = store.items.clone();
                                            store.add_with_rects(
                                                *page,
                                                AnnotKind::Note,
                                                color,
                                                *rect,
                                                rects.clone(),
                                                quote,
                                                &body,
                                                now_ms(),
                                            );
                                            match persist(&mut store) {
                                                Ok(()) => {
                                                    toast = Some((
                                                        "note saved".to_string(),
                                                        Instant::now() + Duration::from_secs(2),
                                                    ));
                                                }
                                                Err(err) => {
                                                    store.items = snapshot;
                                                    toast = Some((
                                                        format!("save failed: {err:#}"),
                                                        Instant::now() + Duration::from_secs(4),
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                    NoteTarget::Edit { id } => {
                                        let snapshot = store.items.clone();
                                        if store.update_note(*id, &body, now_ms()) {
                                            match persist(&mut store) {
                                                Ok(()) => {
                                                    toast = Some((
                                                        "note saved".to_string(),
                                                        Instant::now() + Duration::from_secs(2),
                                                    ));
                                                }
                                                Err(err) => {
                                                    store.items = snapshot;
                                                    toast = Some((
                                                        format!("save failed: {err:#}"),
                                                        Instant::now() + Duration::from_secs(4),
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                }
                                next_mode = Some(Mode::Reading);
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
                                let count = store.filtered(filter).len();
                                match key.code {
                                    KeyCode::Esc | KeyCode::Char('t') | KeyCode::Char('q') => {
                                        next_mode = Some(Mode::Reading);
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
                                    KeyCode::Up | KeyCode::Char('k') => {
                                        *selected = selected.saturating_sub(1);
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
                                        let matches = store.filtered(filter);
                                        if let Some(annot) = matches
                                            .get((*selected).min(matches.len().saturating_sub(1)))
                                        {
                                            let page = annot.page.max(0) as usize;
                                            let y0 = annot.rect[1];
                                            jump_to_location!(page, y0);
                                        }
                                        next_mode = Some(Mode::Reading);
                                        need_draw = true;
                                    }
                                    KeyCode::Char('e') => {
                                        let picked = store
                                            .filtered(filter)
                                            .get((*selected).min(count.saturating_sub(1)))
                                            .map(|annot| (annot.id, annot.note.clone()));
                                        if let Some((id, text)) = picked {
                                            if store.read_only {
                                                toast = Some((
                                                    "annotations are read-only".to_string(),
                                                    Instant::now() + Duration::from_secs(3),
                                                ));
                                            } else {
                                                next_mode = Some(Mode::NoteInput {
                                                    target: NoteTarget::Edit { id },
                                                    text,
                                                });
                                            }
                                        }
                                    }
                                    KeyCode::Char('d') => {
                                        let picked = store
                                            .filtered(filter)
                                            .get((*selected).min(count.saturating_sub(1)))
                                            .map(|annot| annot.id);
                                        if let Some(id) = picked {
                                            if store.read_only {
                                                toast = Some((
                                                    "annotations are read-only".to_string(),
                                                    Instant::now() + Duration::from_secs(3),
                                                ));
                                                *confirm_delete = None;
                                            } else if *confirm_delete == Some(id) {
                                                let snapshot = store.items.clone();
                                                if let Some(removed) = store.remove(id) {
                                                    undo_annot = Some(removed);
                                                    match persist(&mut store) {
                                                        Ok(()) => {
                                                            toast = Some((
                                                                "deleted (press u to undo)"
                                                                    .to_string(),
                                                                Instant::now()
                                                                    + Duration::from_secs(4),
                                                            ));
                                                        }
                                                        Err(err) => {
                                                            store.items = snapshot;
                                                            undo_annot = None;
                                                            toast = Some((
                                                                format!("save failed: {err:#}"),
                                                                Instant::now()
                                                                    + Duration::from_secs(4),
                                                            ));
                                                        }
                                                    }
                                                }
                                                *confirm_delete = None;
                                                let remaining = store.filtered(filter).len();
                                                *selected =
                                                    (*selected).min(remaining.saturating_sub(1));
                                            } else {
                                                *confirm_delete = Some(id);
                                            }
                                            need_draw = true;
                                        }
                                    }
                                    KeyCode::Char('u') => {
                                        if store.read_only {
                                            toast = Some((
                                                "annotations are read-only".to_string(),
                                                Instant::now() + Duration::from_secs(3),
                                            ));
                                        } else if let Some(annot) = undo_annot.take() {
                                            let snapshot = store.items.clone();
                                            store.restore(annot);
                                            match persist(&mut store) {
                                                Ok(()) => {
                                                    toast = Some((
                                                        "restored".to_string(),
                                                        Instant::now() + Duration::from_secs(2),
                                                    ));
                                                }
                                                Err(err) => {
                                                    store.items = snapshot;
                                                    toast = Some((
                                                        format!("save failed: {err:#}"),
                                                        Instant::now() + Duration::from_secs(4),
                                                    ));
                                                }
                                            }
                                        }
                                        need_draw = true;
                                    }
                                    KeyCode::Char('y') => {
                                        let markdown = store.to_markdown();
                                        match annot_dir.as_deref() {
                                            Some(dir) => {
                                                match annotations::write_markdown_export(
                                                    dir, &annot_key, &store,
                                                ) {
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
                        Mode::AnnotView { id } => {
                            let id = *id;
                            match key.code {
                                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => {
                                    next_mode = Some(Mode::Reading);
                                    need_clear = true;
                                    need_draw = true;
                                }
                                KeyCode::Char('e') => {
                                    if store.read_only {
                                        toast = Some((
                                            "annotations are read-only".to_string(),
                                            Instant::now() + Duration::from_secs(3),
                                        ));
                                        next_mode = Some(Mode::Reading);
                                        need_clear = true;
                                        need_draw = true;
                                    } else if let Some(annot) = store.get(id) {
                                        next_mode = Some(Mode::NoteInput {
                                            target: NoteTarget::Edit { id },
                                            text: annot.note.clone(),
                                        });
                                        need_clear = true;
                                        need_draw = true;
                                    }
                                }
                                KeyCode::Char('d') | KeyCode::Backspace | KeyCode::Delete => {
                                    if store.read_only {
                                        toast = Some((
                                            "annotations are read-only".to_string(),
                                            Instant::now() + Duration::from_secs(3),
                                        ));
                                    } else {
                                        let snapshot = store.items.clone();
                                        let removed = store.remove(id);
                                        match persist(&mut store) {
                                            Ok(()) => {
                                                undo_annot = removed;
                                                toast = Some((
                                                    "deleted · press t then u to undo".to_string(),
                                                    Instant::now() + Duration::from_secs(4),
                                                ));
                                            }
                                            Err(err) => {
                                                store.items = snapshot;
                                                toast = Some((
                                                    format!("save failed: {err:#}"),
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
                                        if store.read_only {
                                            toast = Some((
                                                "annotations are read-only".to_string(),
                                                Instant::now() + Duration::from_secs(3),
                                            ));
                                            next_mode = Some(Mode::Reading);
                                            need_clear = true;
                                            need_draw = true;
                                        } else {
                                            let snapshot = store.items.clone();
                                            if store.update_color(id, picked, now_ms())
                                                && let Err(err) = persist(&mut store)
                                            {
                                                store.items = snapshot;
                                                toast = Some((
                                                    format!("save failed: {err:#}"),
                                                    Instant::now() + Duration::from_secs(4),
                                                ));
                                            }
                                            need_draw = true;
                                        }
                                    }
                                }
                                KeyCode::Char('y') => {
                                    match store.get(id).map(annotation_copy_text) {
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
                        Mode::Reading => match key.code {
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
                                } else {
                                    should_quit = true;
                                }
                            }
                            KeyCode::Down | KeyCode::Char('j') => {
                                last_scroll_dir = 1;
                                let outcome = scroll_step(
                                    key_step as i64,
                                    &mut doc_y,
                                    &layout,
                                    view_h_px,
                                    view_mode,
                                );
                                apply_scroll!(outcome);
                            }
                            KeyCode::Up | KeyCode::Char('k') => {
                                last_scroll_dir = -1;
                                let outcome = scroll_step(
                                    -(key_step as i64),
                                    &mut doc_y,
                                    &layout,
                                    view_h_px,
                                    view_mode,
                                );
                                apply_scroll!(outcome);
                            }
                            KeyCode::Char('d') => {
                                last_scroll_dir = 1;
                                let outcome = scroll_step(
                                    half_y as i64,
                                    &mut doc_y,
                                    &layout,
                                    view_h_px,
                                    view_mode,
                                );
                                apply_scroll!(outcome);
                            }
                            KeyCode::Char('u') => {
                                last_scroll_dir = -1;
                                let outcome = scroll_step(
                                    -(half_y as i64),
                                    &mut doc_y,
                                    &layout,
                                    view_h_px,
                                    view_mode,
                                );
                                apply_scroll!(outcome);
                            }
                            KeyCode::Char(' ') if shift => {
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
                                let current = layout.center_page(doc_y, view_h_px);
                                goto_page_top!(current.saturating_add(1));
                            }
                            KeyCode::PageUp | KeyCode::BackTab => {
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
                                goto_page_top!(total_pages as usize - 1);
                            }
                            KeyCode::Backspace => {
                                if let Some(anchor) = jump_stack.pop() {
                                    let page = anchor.page.min(total_pages as usize - 1);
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
                                    format!("crop: {}", if crop_enabled { "on" } else { "off" }),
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
                            KeyCode::Char('s') => {
                                tool = ToolMode::Snip;
                                need_draw = true;
                            }
                            KeyCode::Char('h') => {
                                tool = ToolMode::Highlight;
                                need_draw = true;
                            }
                            KeyCode::Char('a') => {
                                tool = ToolMode::Note;
                                need_draw = true;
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
                            KeyCode::Char('y') | KeyCode::Char('@') => {
                                let page = layout.center_page(doc_y, view_h_px);
                                if let Some(rect) = layout
                                    .visible_page_rect(page, doc_y, scroll_x, view_w_px, view_h_px)
                                    && let Some(slot) = layout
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
                                    confirm_delete: None,
                                });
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
                            KeyCode::Char('n') | KeyCode::Char('N') if !search_hits.is_empty() => {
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
                        },
                    }
                    if let Some(next) = next_mode {
                        mode = next;
                        need_draw = true;
                    }
                }
                Event::Mouse(mouse) if matches!(mode, Mode::Reading) => {
                    let vx = (mouse.column as u32 * metrics.cell_w + metrics.cell_w / 2)
                        .min(view_w_px.saturating_sub(1));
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
                            if mouse.row < canvas_rows
                                && let Some((start_page, _, _)) =
                                    layout.viewport_to_page(vx, vy, doc_y, scroll_x, view_h_px)
                            {
                                drag = Some(DragState {
                                    page: start_page,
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
                            if let Some(state) = drag.take() {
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
                                                    let snapshot = store.items.clone();
                                                    match selection {
                                                        Some(sel) => {
                                                            let union =
                                                                bounding_norm_rect(&sel.rects)
                                                                    .unwrap_or(norm);
                                                            let quote = sel.quote;
                                                            store.add_with_rects(
                                                                state.page as i32,
                                                                AnnotKind::Highlight,
                                                                color,
                                                                union,
                                                                sel.rects,
                                                                &quote,
                                                                "",
                                                                now_ms(),
                                                            );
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
                                                            store.add(
                                                                state.page as i32,
                                                                AnnotKind::Highlight,
                                                                color,
                                                                norm,
                                                                &quote,
                                                                "",
                                                                now_ms(),
                                                            );
                                                        }
                                                    }
                                                    match persist(&mut store) {
                                                        Ok(()) => {
                                                            toast = Some((
                                                                "highlight saved · click it to edit/delete · t drawer"
                                                                    .to_string(),
                                                                Instant::now()
                                                                    + Duration::from_secs(3),
                                                            ));
                                                        }
                                                        Err(err) => {
                                                            store.items = snapshot;
                                                            toast = Some((
                                                                format!("save failed: {err:#}"),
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
                                                            page: state.page as i32,
                                                            rect: note_rect,
                                                            rects: note_rects,
                                                            quote,
                                                        },
                                                        text: String::new(),
                                                    };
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
                                        let mut hit_id = None;
                                        let badge_size = ((metrics.cell_w * 4) / 5).max(8);
                                        for annot in store.on_page(page as i32) {
                                            if annot.kind != AnnotKind::Note {
                                                continue;
                                            }
                                            let Some(norm) = annot.norm_rect() else {
                                                continue;
                                            };
                                            let badge = crate::scroll::badge_norm_rect(
                                                norm, crop, slot.w, slot.h, badge_size,
                                            );
                                            if badge.contains(nx, ny, 0.0, 0.0) {
                                                hit_id = Some(annot.id);
                                                break;
                                            }
                                        }
                                        if hit_id.is_none() {
                                            hit_id =
                                                store.hit_test(page as i32, nx, ny, tol_x, tol_y);
                                        }

                                        if let Some(id) = hit_id {
                                            mode = Mode::AnnotView { id };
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
                                                        page: page as i32,
                                                        rect: point,
                                                        rects: Vec::new(),
                                                        quote: String::new(),
                                                    },
                                                    text: String::new(),
                                                };
                                            }
                                        } else {
                                            if let Some(target) = link_target_at_cropped_pixel(
                                                &doc,
                                                page as i32,
                                                crop,
                                                slot.w,
                                                slot.h,
                                                px_x,
                                                px_y,
                                            ) {
                                                match target {
                                                    LinkTarget::Page(target_page) => {
                                                        jump_to_location!(
                                                            target_page.max(0) as usize,
                                                            0.0f32
                                                        );
                                                    }
                                                    LinkTarget::Web(url) => {
                                                        let msg = match open_external_url(&url) {
                                                            Ok(()) => format!("opened {url}"),
                                                            Err(_) => {
                                                                let mut out = io::stdout();
                                                                match copy_to_clipboard(
                                                                    &mut out, &url,
                                                                ) {
                                                                    Ok(()) => {
                                                                        format!("copied {url}")
                                                                    }
                                                                    Err(err) => format!(
                                                                        "failed to open link: {err}"
                                                                    ),
                                                                }
                                                            }
                                                        };
                                                        toast = Some((
                                                            msg,
                                                            Instant::now() + Duration::from_secs(4),
                                                        ));
                                                    }
                                                    LinkTarget::Mailto(address) => {
                                                        let mut out = io::stdout();
                                                        let msg = match copy_to_clipboard(
                                                            &mut out, &address,
                                                        ) {
                                                            Ok(()) => {
                                                                format!("copied {address}")
                                                            }
                                                            Err(err) => format!(
                                                                "failed to copy {address}: {err}"
                                                            ),
                                                        };
                                                        toast = Some((
                                                            msg,
                                                            Instant::now() + Duration::from_secs(4),
                                                        ));
                                                    }
                                                    LinkTarget::Blocked(reason) => {
                                                        toast = Some((
                                                            format!("blocked {reason}: link"),
                                                            Instant::now() + Duration::from_secs(4),
                                                        ));
                                                    }
                                                }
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
                Event::Paste(text) => match &mut mode {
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
                    _ => {}
                },
                Event::Resize(_, _) => {
                    drag = None;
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
                }
                _ => {}
            }
        }

        if scroll_delta_ticks != 0 {
            let ticks = std::mem::take(&mut scroll_delta_ticks);
            let dy = (ticks as i64).saturating_mul(wheel_step as i64);
            last_scroll_dir = if dy >= 0 { 1 } else { -1 };
            let outcome = scroll_step(dy, &mut doc_y, &layout, view_h_px, view_mode);
            apply_scroll!(outcome);
        }

        if should_quit {
            break;
        }
    }

    let anchor = layout.top_anchor(doc_y);
    let slot_h = layout
        .slot_for_page(anchor.page)
        .and_then(|si| layout.slots.get(si))
        .map(|slot| slot.h)
        .unwrap_or(1)
        .max(1);
    if let Ok(dir) = state_dir() {
        let _ = save_state(
            &dir,
            &source.state_key,
            DocState {
                page_index: anchor.page as i32,
                page_frac: Some(anchor.frac),
                scroll_y: (anchor.frac * slot_h as f32).round() as u32,
                zoom,
                fit_mode,
                crop_enabled,
                ink_mode,
                view_mode,
            },
        );
    }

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

    #[test]
    fn annotation_overlays_cover_every_line_and_one_badge() {
        let line = |x0: f32, y0: f32, x1: f32, y1: f32| NormRect { x0, y0, x1, y1 };
        let mut store = AnnotationStore::new("Doc", 2);

        let highlight_union = line(0.10, 0.30, 0.80, 0.38);
        store.add_with_rects(
            0,
            AnnotKind::Highlight,
            HighlightColor::Amber,
            highlight_union,
            vec![line(0.10, 0.30, 0.75, 0.32), line(0.12, 0.36, 0.80, 0.38)],
            "line one line two",
            "",
            1,
        );
        let highlight = annotation_overlays(0, store.on_page(0), 8);
        assert_eq!(highlight.len(), 2);
        assert!(
            highlight
                .iter()
                .all(|o| o.page == 0 && o.fill_pct == 28 && o.border_px == 0 && o.badge_px == 0)
        );
        assert!(annotation_overlays(1, store.on_page(1), 8).is_empty());

        let note_union = line(0.20, 0.50, 0.60, 0.60);
        store.add_with_rects(
            1,
            AnnotKind::Note,
            HighlightColor::Sky,
            note_union,
            vec![line(0.20, 0.50, 0.55, 0.54), line(0.22, 0.56, 0.60, 0.60)],
            "note quote",
            "body",
            2,
        );
        let note = annotation_overlays(1, store.on_page(1), 8);
        assert_eq!(note.len(), 3);
        let filled: Vec<&Overlay> = note.iter().filter(|o| o.fill_pct == 14).collect();
        assert_eq!(filled.len(), 2);
        assert!(filled.iter().all(|o| o.badge_px == 0 && o.border_px == 0));
        let badges: Vec<&Overlay> = note.iter().filter(|o| o.badge_px == 8).collect();
        assert_eq!(badges.len(), 1, "one badge per note");
        assert_eq!(badges[0].rect, note_union);
        assert_eq!(badges[0].fill_pct, 0);

        let mut legacy = AnnotationStore::new("Doc", 1);
        legacy.add(
            0,
            AnnotKind::Note,
            HighlightColor::Mint,
            line(0.3, 0.3, 0.5, 0.4),
            "",
            "single",
            3,
        );
        let single = annotation_overlays(0, legacy.on_page(0), 8);
        assert_eq!(single.len(), 1);
        assert_eq!(
            (single[0].fill_pct, single[0].border_px, single[0].badge_px),
            (14, 1, 8)
        );

        let point = NormRect {
            x0: 0.5,
            y0: 0.5,
            x1: 0.5,
            y1: 0.5,
        };
        legacy.add(
            0,
            AnnotKind::Note,
            HighlightColor::Rose,
            point,
            "",
            "pin",
            4,
        );
        let pinned = annotation_overlays(0, legacy.on_page(0), 8);
        let pin = pinned
            .iter()
            .find(|o| o.badge_px == 8 && o.rect == point)
            .expect("point badge");
        assert_eq!((pin.fill_pct, pin.border_px), (0, 0));
    }
}
