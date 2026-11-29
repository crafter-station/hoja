use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;
use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::event::{
    self, DisableFocusChange, DisableMouseCapture, EnableFocusChange, EnableMouseCapture, Event,
    KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use crossterm::execute;
use crossterm::style::{Color, ResetColor, SetBackgroundColor, SetForegroundColor};
use crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode,
    enable_raw_mode,
};

use crate::compile::{SourceKind, compile_markdown, compile_tex};
use crate::doc::{
    OutlineEntry, PdfEngine, RenderedPage, SearchHit, compute_doc_crops, extract_outline,
    extract_text_in_cropped_rect, link_destination_at_cropped_pixel, render_page_fitted,
    render_region_paper_2x, search_document,
};
use crate::handoff::{copy_to_clipboard, handoff_root_dir, write_handoff_bundle};
use crate::kitty::{TerminalMetrics, clear_all_images, delete_image, present_rgba_direct};
use crate::layout::{CropBox, FitMode, SourceRect, compute_placement};
use crate::recolor::{InkMode, PixelRect, recolor_page_rgba};
use crate::source::ResolvedSource;
use crate::state::{DocState, load_state, save_state, state_dir};
use crate::theme::{Rgb, Theme, ThemeSource, probe_theme};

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
            EnableFocusChange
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
            DisableFocusChange,
            DisableMouseCapture,
            Show,
            LeaveAlternateScreen
        );
        let _ = disable_raw_mode();
    }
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
}

fn slice_rgba(src: &[u8], src_w: u32, x: u32, y: u32, w: u32, h: u32) -> Vec<u8> {
    if x == 0 && y == 0 && w == src_w && src.len() == (w as usize) * (h as usize) * 4 {
        return src.to_vec();
    }
    let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
    let row_bytes = (w as usize) * 4;
    for row in 0..h {
        let s = (((y + row) as usize) * (src_w as usize) + (x as usize)) * 4;
        let d = (row as usize) * row_bytes;
        out[d..d + row_bytes].copy_from_slice(&src[s..s + row_bytes]);
    }
    out
}

fn cell_to_page_pixel(
    col: u16,
    row: u16,
    placement: SourceRect,
    page_w: u32,
    page_h: u32,
) -> Option<(u32, u32)> {
    let img_c0 = placement.dst_col;
    let img_c1 = placement.dst_col.saturating_add(placement.dst_cols);
    let img_r0 = placement.dst_row;
    let img_r1 = placement.dst_row.saturating_add(placement.dst_rows);
    if col < img_c0 || col >= img_c1 || row < img_r0 || row >= img_r1 {
        return None;
    }
    let rel_x = (col - img_c0) as f32 / placement.dst_cols.max(1) as f32;
    let rel_y = (row - img_r0) as f32 / placement.dst_rows.max(1) as f32;
    let px_x = (placement.x + (rel_x * placement.w as f32).round() as u32).min(page_w.saturating_sub(1));
    let px_y = (placement.y + (rel_y * placement.h as f32).round() as u32).min(page_h.saturating_sub(1));
    Some((px_x, px_y))
}

fn cell_drag_to_page_rect(
    start: (u16, u16),
    end: (u16, u16),
    placement: SourceRect,
    page_w: u32,
    page_h: u32,
) -> Option<PixelRect> {
    let c0 = start.0.min(end.0);
    let c1 = start.0.max(end.0);
    let r0 = start.1.min(end.1);
    let r1 = start.1.max(end.1);

    if c1.saturating_sub(c0) < 2 && r1.saturating_sub(r0) < 1 {
        return None;
    }

    let img_c0 = placement.dst_col;
    let img_c1 = placement.dst_col.saturating_add(placement.dst_cols);
    let img_r0 = placement.dst_row;
    let img_r1 = placement.dst_row.saturating_add(placement.dst_rows);

    let ic0 = c0.clamp(img_c0, img_c1);
    let ic1 = (c1 + 1).clamp(img_c0, img_c1);
    let ir0 = r0.clamp(img_r0, img_r1);
    let ir1 = (r1 + 1).clamp(img_r0, img_r1);

    if ic1 <= ic0 || ir1 <= ir0 {
        return None;
    }

    let rel_x0 = (ic0 - img_c0) as f32 / placement.dst_cols.max(1) as f32;
    let rel_x1 = (ic1 - img_c0) as f32 / placement.dst_cols.max(1) as f32;
    let rel_y0 = (ir0 - img_r0) as f32 / placement.dst_rows.max(1) as f32;
    let rel_y1 = (ir1 - img_r0) as f32 / placement.dst_rows.max(1) as f32;

    let x0 = (placement.x + (rel_x0 * placement.w as f32).floor() as u32).min(page_w.saturating_sub(1));
    let x1 = (placement.x + (rel_x1 * placement.w as f32).ceil() as u32).clamp(x0 + 1, page_w);
    let y0 = (placement.y + (rel_y0 * placement.h as f32).floor() as u32).min(page_h.saturating_sub(1));
    let y1 = (placement.y + (rel_y1 * placement.h as f32).ceil() as u32).clamp(y0 + 1, page_h);

    Some(PixelRect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    })
}

fn blend_rect_on_slice(
    slice: &mut [u8],
    slice_w: u32,
    slice_h: u32,
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
    color: Rgb,
    fill_alpha_pct: u16,
    border_px: u32,
) {
    let x0 = x0.min(slice_w);
    let x1 = x1.min(slice_w);
    let y0 = y0.min(slice_h);
    let y1 = y1.min(slice_h);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let keep = 100u16.saturating_sub(fill_alpha_pct);
    for y in y0..y1 {
        let row_off = (y as usize) * (slice_w as usize) * 4;
        let on_h = border_px > 0 && (y < y0 + border_px || y >= y1.saturating_sub(border_px));
        for x in x0..x1 {
            let idx = row_off + (x as usize) * 4;
            let on_v = border_px > 0 && (x < x0 + border_px || x >= x1.saturating_sub(border_px));
            if on_h || on_v {
                slice[idx] = color.r;
                slice[idx + 1] = color.g;
                slice[idx + 2] = color.b;
            } else {
                slice[idx] = ((slice[idx] as u16 * keep + color.r as u16 * fill_alpha_pct) / 100) as u8;
                slice[idx + 1] =
                    ((slice[idx + 1] as u16 * keep + color.g as u16 * fill_alpha_pct) / 100) as u8;
                slice[idx + 2] =
                    ((slice[idx + 2] as u16 * keep + color.b as u16 * fill_alpha_pct) / 100) as u8;
            }
        }
    }
}

fn draw_pixel_drag_overlay(
    slice: &mut [u8],
    slice_w: u32,
    slice_h: u32,
    start: (u16, u16),
    end: (u16, u16),
    placement: SourceRect,
    border_rgb: Rgb,
) {
    let c0 = start.0.min(end.0);
    let c1 = start.0.max(end.0);
    let r0 = start.1.min(end.1);
    let r1 = start.1.max(end.1);

    let img_c0 = placement.dst_col;
    let img_c1 = placement.dst_col.saturating_add(placement.dst_cols);
    let img_r0 = placement.dst_row;
    let img_r1 = placement.dst_row.saturating_add(placement.dst_rows);

    let ic0 = c0.clamp(img_c0, img_c1);
    let ic1 = (c1 + 1).clamp(img_c0, img_c1);
    let ir0 = r0.clamp(img_r0, img_r1);
    let ir1 = (r1 + 1).clamp(img_r0, img_r1);
    if ic1 <= ic0 || ir1 <= ir0 {
        return;
    }

    let x0 = (((ic0 - img_c0) as f32 / placement.dst_cols.max(1) as f32) * slice_w as f32)
        .floor()
        .clamp(0.0, slice_w.saturating_sub(1) as f32) as u32;
    let x1 = (((ic1 - img_c0) as f32 / placement.dst_cols.max(1) as f32) * slice_w as f32)
        .ceil()
        .clamp((x0 + 1) as f32, slice_w as f32) as u32;
    let y0 = (((ir0 - img_r0) as f32 / placement.dst_rows.max(1) as f32) * slice_h as f32)
        .floor()
        .clamp(0.0, slice_h.saturating_sub(1) as f32) as u32;
    let y1 = (((ir1 - img_r0) as f32 / placement.dst_rows.max(1) as f32) * slice_h as f32)
        .ceil()
        .clamp((y0 + 1) as f32, slice_h as f32) as u32;

    blend_rect_on_slice(slice, slice_w, slice_h, x0, y0, x1, y1, border_rgb, 18, 3);
}

fn draw_search_highlights(
    slice: &mut [u8],
    page_w: u32,
    page_h: u32,
    placement: SourceRect,
    crop: CropBox,
    page_index: i32,
    hits: &[SearchHit],
    active_hit: usize,
) {
    for (idx, hit) in hits.iter().enumerate() {
        if hit.page_index != page_index {
            continue;
        }
        let cx0 = (((hit.norm_x0 - crop.left) / crop.width_frac()) * page_w as f32).floor() as i32;
        let cx1 = (((hit.norm_x1 - crop.left) / crop.width_frac()) * page_w as f32).ceil() as i32;
        let cy0 = (((hit.norm_y0 - crop.top) / crop.height_frac()) * page_h as f32).floor() as i32;
        let cy1 = (((hit.norm_y1 - crop.top) / crop.height_frac()) * page_h as f32).ceil() as i32;

        let sx0 = (cx0 - placement.x as i32).max(0) as u32;
        let sy0 = (cy0 - placement.y as i32).max(0) as u32;
        let sx1 = (cx1 - placement.x as i32).min(placement.w as i32).max(0) as u32;
        let sy1 = (cy1 - placement.y as i32).min(placement.h as i32).max(0) as u32;

        if sx1 > sx0 && sy1 > sy0 {
            let is_active = idx == active_hit;
            let color = if is_active {
                Rgb::new(0xf9, 0x73, 0x16)
            } else {
                Rgb::new(0xfa, 0xcc, 0x15)
            };
            blend_rect_on_slice(
                slice,
                placement.w,
                placement.h,
                sx0.saturating_sub(2),
                sy0.saturating_sub(2),
                sx1 + 2,
                sy1 + 2,
                color,
                if is_active { 40 } else { 24 },
                if is_active { 2 } else { 0 },
            );
        }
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

fn draw_outline_modal(
    out: &mut impl Write,
    metrics: TerminalMetrics,
    entries: &[OutlineEntry],
    filter: &str,
    selected: usize,
    theme: Theme,
) -> Result<()> {
    let matches = filtered_outline(entries, filter);
    let width = metrics.cols as usize;
    let list_rows = metrics.rows.saturating_sub(3) as usize;

    execute!(
        out,
        SetBackgroundColor(Color::Rgb {
            r: theme.bg.r,
            g: theme.bg.g,
            b: theme.bg.b,
        }),
        SetForegroundColor(Color::Rgb {
            r: theme.fg.r,
            g: theme.fg.g,
            b: theme.fg.b,
        }),
        MoveTo(0, 0),
        Clear(ClearType::All)
    )?;

    let header = format!(
        " Outline ({}/{})  filter: {}_",
        matches.len(),
        entries.len(),
        filter
    );
    out.write_all(header.chars().take(width).collect::<String>().as_bytes())?;

    let start_idx = if selected >= list_rows && list_rows > 0 {
        selected + 1 - list_rows
    } else {
        0
    };

    for (row_offset, entry) in matches.iter().skip(start_idx).take(list_rows).enumerate() {
        let abs_idx = start_idx + row_offset;
        let indent = "  ".repeat(entry.depth.min(4));
        let marker = if abs_idx == selected { ">" } else { " " };
        let page_str = format!("p {}", entry.page_index + 1);
        let left = format!(" {marker} {indent}{}", entry.title);
        let pad = width.saturating_sub(left.chars().count() + page_str.len() + 1);
        let line = if pad > 0 {
            format!("{left}{}{page_str} ", " ".repeat(pad))
        } else {
            left.chars().take(width).collect()
        };

        execute!(out, MoveTo(0, (row_offset + 2) as u16))?;
        if abs_idx == selected {
            execute!(
                out,
                SetBackgroundColor(Color::Rgb {
                    r: theme.fg.r,
                    g: theme.fg.g,
                    b: theme.fg.b,
                }),
                SetForegroundColor(Color::Rgb {
                    r: theme.bg.r,
                    g: theme.bg.g,
                    b: theme.bg.b,
                })
            )?;
            out.write_all(line.as_bytes())?;
            execute!(
                out,
                SetBackgroundColor(Color::Rgb {
                    r: theme.bg.r,
                    g: theme.bg.g,
                    b: theme.bg.b,
                }),
                SetForegroundColor(Color::Rgb {
                    r: theme.fg.r,
                    g: theme.fg.g,
                    b: theme.fg.b,
                })
            )?;
        } else {
            out.write_all(line.as_bytes())?;
        }
    }

    if matches.is_empty() {
        execute!(out, MoveTo(2, 2))?;
        out.write_all(b"(no outline entries match)")?;
    }

    let footer_row = metrics.rows.saturating_sub(1);
    execute!(out, MoveTo(0, footer_row))?;
    let footer = " type to filter  Up/Down: move  Enter: jump  Esc: close ";
    out.write_all(footer.chars().take(width).collect::<String>().as_bytes())?;
    execute!(out, ResetColor)?;
    Ok(())
}

fn file_mtime(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

pub fn run_reader(source: &ResolvedSource, start_paper_mode: bool, watch: bool) -> Result<()> {
    let engine = PdfEngine::load()?;
    let mut doc = engine.open(&source.pdf_path)?;
    let mut total_pages = doc.pages().len();
    if total_pages == 0 {
        anyhow::bail!("PDF has 0 pages");
    }

    let mut abs_path = source.pdf_path.clone();
    let mut crops = compute_doc_crops(&doc);
    let mut outline = extract_outline(&doc);
    let mut theme = probe_theme(Duration::from_millis(150));

    let saved = state_dir()
        .ok()
        .and_then(|dir| load_state(&dir, &source.state_key))
        .unwrap_or_default();

    let _guard = TerminalGuard::enter()?;

    let title = source.display_title.as_str();

    let mut page_index: i32 = saved.page_index.clamp(0, total_pages - 1);
    let mut ink_mode = if start_paper_mode {
        InkMode::Paper
    } else {
        saved.ink_mode
    };
    let mut fit_mode = saved.fit_mode;
    let mut crop_enabled = saved.crop_enabled;
    let mut zoom: f32 = saved.zoom;
    let mut scroll_x: u32 = 0;
    let mut scroll_y: u32 = saved.scroll_y;

    let mut mode = Mode::Reading;
    let mut search_query = String::new();
    let mut search_hits: Vec<SearchHit> = Vec::new();
    let mut active_hit: usize = 0;
    let mut pending_scroll_norm_y: Option<f32> = None;
    let mut jump_stack: Vec<(i32, u32)> = Vec::new();

    let mut last_mtime = if watch {
        source.watch_path.as_deref().and_then(file_mtime)
    } else {
        None
    };
    let mut last_watch_poll = Instant::now();

    let mut next_id: u32 = 1;
    let mut shown_id: Option<u32> = None;
    let mut cached: Option<RenderedPage> = None;
    let mut last_placement: Option<SourceRect> = None;
    let mut drag: Option<((u16, u16), (u16, u16))> = None;
    let mut toast: Option<(String, Instant)> = None;
    let mut need_render = true;
    let mut need_draw = true;
    let mut need_clear = true;

    loop {
        if watch
            && last_watch_poll.elapsed() >= Duration::from_millis(350)
            && let Some(watch_path) = source.watch_path.as_deref()
        {
            last_watch_poll = Instant::now();
            let current_mtime = file_mtime(watch_path);
            if current_mtime.is_some() && current_mtime != last_mtime {
                last_mtime = current_mtime;
                let compiled_pdf = match source.kind {
                    SourceKind::Pdf => Ok(watch_path.to_path_buf()),
                    SourceKind::Tex => compile_tex(watch_path),
                    SourceKind::Markdown => compile_markdown(watch_path),
                };
                match compiled_pdf.and_then(|pdf_path| engine.open(&pdf_path).map(|d| (pdf_path, d)))
                {
                    Ok((pdf_path, new_doc)) => {
                        let new_total = new_doc.pages().len();
                        if new_total > 0 {
                            doc = new_doc;
                            total_pages = new_total;
                            abs_path = pdf_path;
                            page_index = page_index.clamp(0, total_pages - 1);
                            crops = compute_doc_crops(&doc);
                            outline = extract_outline(&doc);
                            if !search_query.is_empty() {
                                search_hits = search_document(&doc, &search_query);
                                active_hit = active_hit.min(search_hits.len().saturating_sub(1));
                            }
                            toast = Some((
                                "reloaded".to_string(),
                                Instant::now() + Duration::from_secs(2),
                            ));
                            need_render = true;
                        }
                    }
                    Err(err) => {
                        let msg = err.to_string().lines().next().unwrap_or("compile error").to_string();
                        toast = Some((msg, Instant::now() + Duration::from_secs(6)));
                        need_draw = true;
                    }
                }
            }
        }
        if let Some((_, expires)) = &toast
            && Instant::now() >= *expires
        {
            toast = None;
            need_draw = true;
        }

        let metrics = TerminalMetrics::query();
        let canvas_rows = metrics.rows.saturating_sub(1).max(1);
        let view_w_px = metrics.cols as u32 * metrics.cell_w;
        let view_h_px = canvas_rows as u32 * metrics.cell_h;
        let active_crop = if crop_enabled {
            crops.for_page(page_index)
        } else {
            CropBox::full()
        };

        if matches!(mode, Mode::Outline { .. }) {
            if need_draw {
                let mut out = io::stdout();
                out.write_all(b"\x1b[?2026h")?;
                if let Some(old) = shown_id.take() {
                    delete_image(&mut out, old)?;
                }
                if let Mode::Outline { filter, selected } = &mode {
                    draw_outline_modal(&mut out, metrics, &outline, filter, *selected, theme)?;
                }
                out.write_all(b"\x1b[?2026l")?;
                out.flush()?;
                need_draw = false;
            }
        } else {
            if need_render {
                let mut rendered = render_page_fitted(
                    &doc,
                    page_index,
                    view_w_px,
                    view_h_px,
                    active_crop,
                    fit_mode,
                    zoom,
                )?;
                if ink_mode == InkMode::Theme {
                    recolor_page_rgba(
                        &mut rendered.rgba,
                        rendered.width,
                        rendered.height,
                        theme,
                        &rendered.image_rects,
                    );
                }

                if let Some(norm_y) = pending_scroll_norm_y.take() {
                    let rel = ((norm_y - active_crop.top) / active_crop.height_frac()).clamp(0.0, 1.0);
                    let target = (rel * rendered.height as f32) as u32;
                    scroll_y = target.saturating_sub(view_h_px / 3);
                }

                let max_y = rendered.height.saturating_sub(view_h_px);
                let max_x = rendered.width.saturating_sub(view_w_px);
                scroll_y = scroll_y.min(max_y);
                scroll_x = scroll_x.min(max_x);
                cached = Some(rendered);
                need_render = false;
                need_draw = true;
            }

            if need_draw && let Some(page) = &cached {
                if let Some(norm_y) = pending_scroll_norm_y.take() {
                    let rel = ((norm_y - active_crop.top) / active_crop.height_frac()).clamp(0.0, 1.0);
                    let target = (rel * page.height as f32) as u32;
                    scroll_y = target.saturating_sub(view_h_px / 3);
                }

                let placement = compute_placement(
                    page.width,
                    page.height,
                    scroll_x,
                    scroll_y,
                    metrics.cols,
                    canvas_rows,
                    metrics.cell_w,
                    metrics.cell_h,
                );
                scroll_x = placement.x;
                scroll_y = placement.y;
                last_placement = Some(placement);

                let mut slice = slice_rgba(
                    &page.rgba,
                    page.width,
                    placement.x,
                    placement.y,
                    placement.w,
                    placement.h,
                );
                if !search_hits.is_empty() {
                    draw_search_highlights(
                        &mut slice,
                        page.width,
                        page.height,
                        placement,
                        active_crop,
                        page_index,
                        &search_hits,
                        active_hit,
                    );
                }
                if let Some((start, end)) = drag {
                    let border_rgb = match ink_mode {
                        InkMode::Theme => theme.fg,
                        InkMode::Paper => Rgb::new(0x25, 0x63, 0xeb),
                    };
                    draw_pixel_drag_overlay(
                        &mut slice,
                        placement.w,
                        placement.h,
                        start,
                        end,
                        placement,
                        border_rgb,
                    );
                }

                let prev_id = shown_id;
                let id = next_id;
                next_id = if next_id >= 1000 { 1 } else { next_id + 1 };
                shown_id = Some(id);

                let mut out = io::stdout();
                out.write_all(b"\x1b[?2026h")?;
                if need_clear {
                    execute!(out, MoveTo(0, 0), Clear(ClearType::All))?;
                    need_clear = false;
                }
                present_rgba_direct(
                    &mut out,
                    id,
                    &slice,
                    placement.w,
                    placement.h,
                    placement.dst_col,
                    placement.dst_row,
                    placement.dst_cols,
                    placement.dst_rows,
                )?;
                if let Some(old) = prev_id {
                    delete_image(&mut out, old)?;
                }

                let status_override = match &mode {
                    Mode::SearchInput { query } => Some(format!("/{query}_")),
                    _ => toast.as_ref().map(|(m, _)| m.clone()),
                };
                let search_badge = if !search_hits.is_empty() {
                    Some(format!(
                        "/{} [{}/{}]",
                        search_query,
                        active_hit + 1,
                        search_hits.len()
                    ))
                } else {
                    None
                };

                draw_status_bar(
                    &mut out,
                    metrics,
                    title,
                    page_index,
                    total_pages,
                    zoom,
                    fit_mode,
                    crop_enabled,
                    ink_mode,
                    theme,
                    status_override.as_deref(),
                    search_badge.as_deref(),
                )?;
                out.write_all(b"\x1b[?2026l")?;
                out.flush()?;
                need_draw = false;
            }
        }

        if !event::poll(Duration::from_millis(200))? {
            continue;
        }

        let step_y = (metrics.cell_h * 5).max(40);
        let half_y = (view_h_px / 2).max(step_y);
        let step_x = (metrics.cell_w * 8).max(32);
        let max_y = cached
            .as_ref()
            .map(|u| u.height.saturating_sub(view_h_px))
            .unwrap_or(0);
        let max_x = cached
            .as_ref()
            .map(|u| u.width.saturating_sub(view_w_px))
            .unwrap_or(0);

        let mut pending = vec![event::read()?];
        while event::poll(Duration::ZERO)? {
            pending.push(event::read()?);
        }

        let mut should_quit = false;
        let mut scroll_delta_ticks: i32 = 0;

        for ev in pending {
            if matches!(mode, Mode::Reading)
                && let Event::Mouse(m) = ev
            {
                match m.kind {
                    MouseEventKind::ScrollDown => {
                        scroll_delta_ticks += 1;
                        continue;
                    }
                    MouseEventKind::ScrollUp => {
                        scroll_delta_ticks -= 1;
                        continue;
                    }
                    _ => {}
                }
            }

            match ev {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                    should_quit = true;
                    break;
                }

                match &mut mode {
                    Mode::SearchInput { query } => {
                        match key.code {
                            KeyCode::Esc => {
                                mode = Mode::Reading;
                                need_draw = true;
                            }
                            KeyCode::Enter => {
                                let q = query.trim().to_string();
                                mode = Mode::Reading;
                                if q.is_empty() {
                                    search_query.clear();
                                    search_hits.clear();
                                    need_draw = true;
                                } else {
                                    search_query = q.clone();
                                    search_hits = search_document(&doc, &q);
                                    if search_hits.is_empty() {
                                        toast = Some((
                                            format!("no matches for '{q}'"),
                                            Instant::now() + Duration::from_secs(3),
                                        ));
                                        need_draw = true;
                                    } else {
                                        active_hit = search_hits
                                            .iter()
                                            .position(|h| h.page_index >= page_index)
                                            .unwrap_or(0);
                                        let hit = &search_hits[active_hit];
                                        jump_stack.push((page_index, scroll_y));
                                        pending_scroll_norm_y = Some(hit.norm_y0);
                                        if hit.page_index != page_index {
                                            page_index = hit.page_index;
                                            need_render = true;
                                        } else {
                                            need_draw = true;
                                        }
                                    }
                                }
                            }
                            KeyCode::Backspace => {
                                query.pop();
                                need_draw = true;
                            }
                            KeyCode::Char(ch) => {
                                query.push(ch);
                                need_draw = true;
                            }
                            _ => {}
                        }
                        continue;
                    }
                    Mode::Outline { filter, selected } => {
                        match key.code {
                            KeyCode::Esc => {
                                mode = Mode::Reading;
                                need_clear = true;
                                need_draw = true;
                            }
                            KeyCode::Up => {
                                *selected = selected.saturating_sub(1);
                                need_draw = true;
                            }
                            KeyCode::Down => {
                                let len = filtered_outline(&outline, filter).len();
                                if *selected + 1 < len {
                                    *selected += 1;
                                    need_draw = true;
                                }
                            }
                            KeyCode::Enter => {
                                let matches = filtered_outline(&outline, filter);
                                if let Some(entry) = matches.get(*selected) {
                                    let target = entry.page_index.clamp(0, total_pages - 1);
                                    jump_stack.push((page_index, scroll_y));
                                    if target != page_index {
                                        page_index = target;
                                        scroll_y = 0;
                                        need_render = true;
                                    } else {
                                        scroll_y = 0;
                                    }
                                }
                                mode = Mode::Reading;
                                need_clear = true;
                                need_draw = true;
                            }
                            KeyCode::Backspace => {
                                filter.pop();
                                *selected = 0;
                                need_draw = true;
                            }
                            KeyCode::Char(ch) => {
                                filter.push(ch);
                                *selected = 0;
                                need_draw = true;
                            }
                            _ => {}
                        }
                        continue;
                    }
                    Mode::Reading => {}
                }

                match key.code {
                    KeyCode::Char('q') => {
                        should_quit = true;
                        break;
                    }
                    KeyCode::Esc => {
                        if !search_hits.is_empty() {
                            search_hits.clear();
                            search_query.clear();
                            need_draw = true;
                        } else {
                            should_quit = true;
                            break;
                        }
                    }
                    KeyCode::Char('/') => {
                        mode = Mode::SearchInput {
                            query: search_query.clone(),
                        };
                        need_draw = true;
                    }
                    KeyCode::Char('n') => {
                        if !search_hits.is_empty() {
                            active_hit = (active_hit + 1) % search_hits.len();
                            let hit = &search_hits[active_hit];
                            pending_scroll_norm_y = Some(hit.norm_y0);
                            if hit.page_index != page_index {
                                page_index = hit.page_index;
                                need_render = true;
                            } else {
                                need_draw = true;
                            }
                        }
                    }
                    KeyCode::Char('N') => {
                        if !search_hits.is_empty() {
                            active_hit = if active_hit == 0 {
                                search_hits.len() - 1
                            } else {
                                active_hit - 1
                            };
                            let hit = &search_hits[active_hit];
                            pending_scroll_norm_y = Some(hit.norm_y0);
                            if hit.page_index != page_index {
                                page_index = hit.page_index;
                                need_render = true;
                            } else {
                                need_draw = true;
                            }
                        }
                    }
                    KeyCode::Char('o') => {
                        if outline.is_empty() {
                            toast = Some((
                                "document has no outline".to_string(),
                                Instant::now() + Duration::from_secs(3),
                            ));
                            need_draw = true;
                        } else {
                            let initial = outline
                                .iter()
                                .rposition(|e| e.page_index <= page_index)
                                .unwrap_or(0);
                            mode = Mode::Outline {
                                filter: String::new(),
                                selected: initial,
                            };
                            need_draw = true;
                        }
                    }
                    KeyCode::Backspace => {
                        if let Some((prev_page, prev_y)) = jump_stack.pop() {
                            scroll_y = prev_y;
                            if prev_page != page_index {
                                page_index = prev_page;
                                need_render = true;
                            } else {
                                need_draw = true;
                            }
                        }
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        if scroll_y < max_y {
                            scroll_y = (scroll_y + step_y).min(max_y);
                            need_draw = true;
                        } else if page_index + 1 < total_pages {
                            page_index += 1;
                            scroll_y = 0;
                            need_render = true;
                        }
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        if scroll_y > 0 {
                            scroll_y = scroll_y.saturating_sub(step_y);
                            need_draw = true;
                        } else if page_index > 0 {
                            page_index -= 1;
                            scroll_y = u32::MAX;
                            need_render = true;
                        }
                    }
                    KeyCode::Char('d') => {
                        if scroll_y < max_y {
                            scroll_y = (scroll_y + half_y).min(max_y);
                            need_draw = true;
                        } else if page_index + 1 < total_pages {
                            page_index += 1;
                            scroll_y = 0;
                            need_render = true;
                        }
                    }
                    KeyCode::Char('u') => {
                        if scroll_y > 0 {
                            scroll_y = scroll_y.saturating_sub(half_y);
                            need_draw = true;
                        } else if page_index > 0 {
                            page_index -= 1;
                            scroll_y = u32::MAX;
                            need_render = true;
                        }
                    }
                    KeyCode::Right => {
                        if max_x > 0 && scroll_x < max_x {
                            scroll_x = (scroll_x + step_x).min(max_x);
                            need_draw = true;
                        } else if page_index + 1 < total_pages {
                            page_index += 1;
                            scroll_x = 0;
                            scroll_y = 0;
                            need_render = true;
                        }
                    }
                    KeyCode::Left => {
                        if max_x > 0 && scroll_x > 0 {
                            scroll_x = scroll_x.saturating_sub(step_x);
                            need_draw = true;
                        } else if page_index > 0 {
                            page_index -= 1;
                            scroll_x = 0;
                            scroll_y = 0;
                            need_render = true;
                        }
                    }
                    KeyCode::PageDown | KeyCode::Char(' ') => {
                        if key.modifiers.contains(KeyModifiers::SHIFT) {
                            if page_index > 0 {
                                page_index -= 1;
                                scroll_y = 0;
                                need_render = true;
                            }
                        } else if page_index + 1 < total_pages {
                            page_index += 1;
                            scroll_y = 0;
                            need_render = true;
                        }
                    }
                    KeyCode::PageUp | KeyCode::BackTab => {
                        if page_index > 0 {
                            page_index -= 1;
                            scroll_y = 0;
                            need_render = true;
                        }
                    }
                    KeyCode::Home | KeyCode::Char('g') => {
                        if page_index != 0 || scroll_y != 0 {
                            jump_stack.push((page_index, scroll_y));
                            page_index = 0;
                            scroll_x = 0;
                            scroll_y = 0;
                            need_render = true;
                        }
                    }
                    KeyCode::End | KeyCode::Char('G') => {
                        let last = total_pages - 1;
                        if page_index != last || scroll_y != 0 {
                            jump_stack.push((page_index, scroll_y));
                            page_index = last;
                            scroll_x = 0;
                            scroll_y = 0;
                            need_render = true;
                        }
                    }
                    KeyCode::Char('+') | KeyCode::Char('=') => {
                        let next = (zoom * 1.15).min(3.0);
                        if (next - zoom).abs() > 0.001 {
                            zoom = next;
                            need_render = true;
                        }
                    }
                    KeyCode::Char('-') => {
                        let next = (zoom / 1.15).max(0.4);
                        if (next - zoom).abs() > 0.001 {
                            zoom = next;
                            need_render = true;
                        }
                    }
                    KeyCode::Char('0') => {
                        if (zoom - 1.0).abs() > 0.001 || scroll_x != 0 {
                            zoom = 1.0;
                            scroll_x = 0;
                            need_render = true;
                        }
                    }
                    KeyCode::Char('f') => {
                        fit_mode = fit_mode.toggle();
                        zoom = 1.0;
                        scroll_x = 0;
                        scroll_y = 0;
                        need_render = true;
                    }
                    KeyCode::Char('m') => {
                        crop_enabled = !crop_enabled;
                        scroll_x = 0;
                        scroll_y = 0;
                        need_render = true;
                    }
                    KeyCode::Char('p') | KeyCode::Char('i') => {
                        ink_mode = ink_mode.toggle();
                        need_render = true;
                    }
                    KeyCode::Char('y') | KeyCode::Char('@') => {
                        if let (Some(page), Some(pl)) = (&cached, last_placement) {
                            let rect = PixelRect {
                                x: pl.x,
                                y: pl.y,
                                w: pl.w,
                                h: pl.h,
                            };
                            if let Ok(msg) = trigger_handoff(
                                &doc,
                                &abs_path,
                                page_index,
                                active_crop,
                                page.width,
                                page.height,
                                rect,
                            ) {
                                toast = Some((msg, Instant::now() + Duration::from_secs(4)));
                                need_draw = true;
                            }
                        }
                    }
                    _ => {}
                }
            }
            Event::Mouse(mouse) if matches!(mode, Mode::Reading) => match mouse.kind {
                MouseEventKind::ScrollDown => {
                    if scroll_y < max_y {
                        scroll_y = (scroll_y + step_y).min(max_y);
                        need_draw = true;
                    } else if page_index + 1 < total_pages {
                        page_index += 1;
                        scroll_y = 0;
                        need_render = true;
                    }
                }
                MouseEventKind::ScrollUp => {
                    if scroll_y > 0 {
                        scroll_y = scroll_y.saturating_sub(step_y);
                        need_draw = true;
                    } else if page_index > 0 {
                        page_index -= 1;
                        scroll_y = u32::MAX;
                        need_render = true;
                    }
                }
                MouseEventKind::Down(MouseButton::Left) => {
                    if mouse.row < canvas_rows {
                        drag = Some(((mouse.column, mouse.row), (mouse.column, mouse.row)));
                    }
                }
                MouseEventKind::Drag(MouseButton::Left) => {
                    if let Some((start, _)) = drag {
                        drag = Some((
                            start,
                            (mouse.column, mouse.row.min(canvas_rows.saturating_sub(1))),
                        ));
                        need_draw = true;
                    }
                }
                MouseEventKind::Up(MouseButton::Left) => {
                    if let Some((start, _)) = drag.take() {
                        let end = (mouse.column, mouse.row.min(canvas_rows.saturating_sub(1)));
                        if let (Some(page), Some(pl)) = (&cached, last_placement) {
                            if let Some(rect) =
                                cell_drag_to_page_rect(start, end, pl, page.width, page.height)
                            {
                                if let Ok(msg) = trigger_handoff(
                                    &doc,
                                    &abs_path,
                                    page_index,
                                    active_crop,
                                    page.width,
                                    page.height,
                                    rect,
                                ) {
                                    toast = Some((msg, Instant::now() + Duration::from_secs(4)));
                                }
                            } else if let Some((px_x, px_y)) =
                                cell_to_page_pixel(end.0, end.1, pl, page.width, page.height)
                                && let Some(target_page) = link_destination_at_cropped_pixel(
                                    &doc,
                                    page_index,
                                    active_crop,
                                    page.width,
                                    page.height,
                                    px_x,
                                    px_y,
                                )
                            {
                                let target = target_page.clamp(0, total_pages - 1);
                                jump_stack.push((page_index, scroll_y));
                                if target != page_index {
                                    page_index = target;
                                    scroll_y = 0;
                                    need_render = true;
                                } else {
                                    scroll_y = 0;
                                }
                            }
                        }
                        need_draw = true;
                    }
                }
                _ => {}
            },
            Event::Resize(_, _) => {
                need_clear = true;
                if matches!(mode, Mode::Outline { .. }) {
                    need_draw = true;
                } else {
                    need_render = true;
                }
            }
            Event::FocusGained => {
                let updated = probe_theme(Duration::from_millis(80));
                if updated.source == ThemeSource::Osc && updated != theme {
                    theme = updated;
                    if matches!(mode, Mode::Outline { .. }) {
                        need_draw = true;
                    } else {
                        need_render = true;
                    }
                }
            }
            _ => {}
        }
        }

        if should_quit {
            break;
        }

        if scroll_delta_ticks > 0 {
            let delta = (scroll_delta_ticks as u32).saturating_mul(step_y);
            if scroll_y < max_y {
                scroll_y = scroll_y.saturating_add(delta).min(max_y);
                need_draw = true;
            } else if page_index + 1 < total_pages {
                page_index += 1;
                scroll_y = 0;
                need_render = true;
            }
        } else if scroll_delta_ticks < 0 {
            let delta = ((-scroll_delta_ticks) as u32).saturating_mul(step_y);
            if scroll_y > 0 {
                scroll_y = scroll_y.saturating_sub(delta);
                need_draw = true;
            } else if page_index > 0 {
                page_index -= 1;
                scroll_y = u32::MAX;
                need_render = true;
            }
        }
    }

    if let Ok(dir) = state_dir() {
        let _ = save_state(
            &dir,
            &source.state_key,
            DocState {
                page_index,
                scroll_y,
                zoom,
                fit_mode,
                crop_enabled,
                ink_mode,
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

#[allow(clippy::too_many_arguments)]
fn draw_status_bar(
    out: &mut impl Write,
    metrics: TerminalMetrics,
    title: &str,
    page_index: i32,
    total_pages: i32,
    zoom: f32,
    fit_mode: FitMode,
    crop_enabled: bool,
    ink_mode: InkMode,
    theme: Theme,
    override_msg: Option<&str>,
    search_badge: Option<&str>,
) -> Result<()> {
    let status_row = metrics.rows.saturating_sub(1);
    let width = metrics.cols as usize;
    let line = if let Some(msg) = override_msg {
        format!(" {msg}").chars().take(width).collect::<String>()
    } else {
        let pct = (zoom * 100.0).round() as u32;
        let crop_label = if crop_enabled { "crop" } else { "full" };
        let badge = search_badge.map(|b| format!("  {b}")).unwrap_or_default();
        let status_left = format!(
            " {title}  p {}/{}  {pct}%  [{}|{}|{}]{badge}",
            page_index + 1,
            total_pages,
            fit_mode.label(),
            crop_label,
            ink_mode.label()
        );
        let status_right = "/: find  o: outline  +/-: zoom  y/drag: agent  q: quit ";
        let pad = width.saturating_sub(status_left.len() + status_right.len());
        if pad > 0 {
            format!("{status_left}{}{status_right}", " ".repeat(pad))
        } else {
            status_left.chars().take(width).collect()
        }
    };
    let padded = if line.len() < width {
        format!("{line}{}", " ".repeat(width - line.len()))
    } else {
        line
    };

    execute!(
        out,
        MoveTo(0, status_row),
        SetBackgroundColor(Color::Rgb {
            r: theme.bg.r,
            g: theme.bg.g,
            b: theme.bg.b,
        }),
        SetForegroundColor(Color::Rgb {
            r: theme.fg.r,
            g: theme.fg.g,
            b: theme.fg.b,
        })
    )?;
    out.write_all(padded.as_bytes())?;
    execute!(out, ResetColor)?;
    Ok(())
}
