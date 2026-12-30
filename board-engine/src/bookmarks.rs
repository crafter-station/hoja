use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use pdfium_render::prelude::*;

#[derive(Debug, Clone)]
pub struct ChapterInfo {
    pub part_index: u32,
    pub part_title: String,
    pub title: String,
    pub first_page: u32,
    pub page_count: u32,
}

pub fn find_pdfium_lib() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("HOJA_PDFIUM_PATH") {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        let bundled = parent.join("../Frameworks/libpdfium.dylib");
        if bundled.is_file() {
            return Some(bundled);
        }
    }
    let home = std::env::var("HOME").unwrap_or_default();
    for cand in [
        format!("{home}/Library/Caches/hoja/lib/libpdfium.dylib"),
        format!("{home}/Library/Caches/resmapdf/lib/libpdfium.dylib"),
        "/opt/homebrew/lib/libpdfium.dylib".to_string(),
        "/usr/local/lib/libpdfium.dylib".to_string(),
    ] {
        let pb = PathBuf::from(cand);
        if pb.is_file() {
            return Some(pb);
        }
    }
    None
}

pub fn load_pdfium() -> Result<Pdfium> {
    let lib = find_pdfium_lib().ok_or_else(|| {
        anyhow!("libpdfium.dylib not found (run `hoja setup` or set HOJA_PDFIUM_PATH)")
    })?;
    let bindings = Pdfium::bind_to_library(&lib)
        .with_context(|| format!("failed to load libpdfium from {}", lib.display()))?;
    Ok(Pdfium::new(bindings))
}

fn bookmark_page(bm: &PdfBookmark<'_>) -> Option<u32> {
    bm.destination()
        .and_then(|d| d.page_index().ok())
        .map(|idx| idx as u32)
}

fn looks_like_chapter_heading(title: &str) -> bool {
    let t = title.trim();
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("chapter ") || lower.starts_with("capítulo ") || lower.starts_with("capitulo ") {
        return true;
    }
    // Numbered chapter heading such as "1. Introduction" or "12. Improving LLM Agents" (not "1.1 ...").
    let mut digits = 0usize;
    for b in t.bytes() {
        if b.is_ascii_digit() {
            digits += 1;
        } else {
            return digits > 0 && digits <= 3 && b == b'.' && t.as_bytes().get(digits + 1) == Some(&b' ');
        }
    }
    false
}

fn looks_like_part_heading(title: &str) -> bool {
    let t = title.trim();
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("part ") || lower.starts_with("parte ") {
        return true;
    }
    // Roman numeral part heading such as "I. Foundations", "II. The Analyze Phase", "IV. Production".
    let Some(dot_idx) = t.find(". ") else {
        return false;
    };
    let prefix = &t[..dot_idx];
    !prefix.is_empty()
        && prefix.len() <= 5
        && prefix.bytes().all(|b| matches!(b, b'I' | b'V' | b'X'))
}

/// Extract chapter structure from PDF bookmarks.
/// Supports both 2-level Part -> Chapter books (like The Stacks Project and The Math Academy Way)
/// and flat 1-level Chapter books whose children are H1/H2 subsections (like O'Reilly books).
pub fn extract_chapters(pdf_path: &Path, total_pages: u32) -> Vec<ChapterInfo> {
    let fallback_title = pdf_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Document")
        .to_string();

    let Ok(pdfium) = load_pdfium() else {
        return vec![ChapterInfo {
            part_index: 0,
            part_title: String::new(),
            title: fallback_title,
            first_page: 0,
            page_count: total_pages,
        }];
    };

    let Ok(doc) = pdfium.load_pdf_from_file(pdf_path, None) else {
        return vec![ChapterInfo {
            part_index: 0,
            part_title: String::new(),
            title: fallback_title,
            first_page: 0,
            page_count: total_pages,
        }];
    };

    let Some(root) = doc.bookmarks().root() else {
        return vec![ChapterInfo {
            part_index: 0,
            part_title: String::new(),
            title: fallback_title,
            first_page: 0,
            page_count: total_pages,
        }];
    };

    // Walk top-level siblings with a strict visit budget so cyclic /Outlines never hang.
    const MAX_BOOKMARK_VISITS: usize = 8192;
    let mut visits = 0usize;
    let mut cycle_or_overflow = false;

    struct TopEntry {
        title: String,
        page: Option<u32>,
        children: Vec<(String, u32)>,
    }

    let mut top_entries: Vec<TopEntry> = Vec::new();
    let mut cur = Some(root);
    while let Some(top) = cur {
        visits += 1;
        if visits > MAX_BOOKMARK_VISITS {
            cycle_or_overflow = true;
            break;
        }
        let top_title = top.title().unwrap_or_default().trim().to_string();
        let top_page = bookmark_page(&top).filter(|&p| p < total_pages);
        let mut children: Vec<(String, u32)> = Vec::new();
        let mut c = top.first_child();
        while let Some(ch) = c {
            visits += 1;
            if visits > MAX_BOOKMARK_VISITS {
                cycle_or_overflow = true;
                break;
            }
            let ch_title = ch.title().unwrap_or_default().trim().to_string();
            if let Some(p) = bookmark_page(&ch)
                && p < total_pages
                && !ch_title.is_empty()
            {
                children.push((ch_title, p));
            }
            c = ch.next_sibling();
        }
        if cycle_or_overflow {
            break;
        }
        top_entries.push(TopEntry {
            title: top_title,
            page: top_page,
            children,
        });
        cur = top.next_sibling();
    }

    if cycle_or_overflow {
        return vec![ChapterInfo {
            part_index: 0,
            part_title: String::new(),
            title: fallback_title,
            first_page: 0,
            page_count: total_pages,
        }];
    }

    // Detect whether top-level bookmarks are already chapters (e.g. O'Reilly books where
    // top-level has "Chapter 1. ..." / "1. Introduction" and children are subsections).
    let top_chapter_hits = top_entries
        .iter()
        .filter(|e| looks_like_chapter_heading(&e.title))
        .count();
    let top_level_is_chapters = top_chapter_hits >= 2;

    let mut raw: Vec<(u32, String, String, u32)> = Vec::new();
    let mut part_idx = 0u32;
    let mut has_nested_parts = false;

    if top_level_is_chapters {
        let mut current_part_title = String::new();
        let mut current_part_idx = 0u32;
        for entry in top_entries {
            if entry.title.is_empty() {
                continue;
            }
            if looks_like_part_heading(&entry.title) {
                has_nested_parts = true;
                current_part_title = entry.title.clone();
                current_part_idx = part_idx;
                part_idx += 1;
                // Expand children when the Part wraps actual chapters (including single-chapter Parts).
                let child_chapters = entry
                    .children
                    .iter()
                    .filter(|(t, _)| looks_like_chapter_heading(t))
                    .count();
                if child_chapters >= 1 {
                    for (ch_title, p) in entry.children {
                        raw.push((current_part_idx, current_part_title.clone(), ch_title, p));
                    }
                }
                continue;
            }
            if let Some(p) = entry.page {
                raw.push((current_part_idx, current_part_title.clone(), entry.title, p));
            }
        }
    } else {
        for entry in top_entries {
            if entry.children.len() >= 2 || entry.title.starts_with("Part ") {
                has_nested_parts = true;
                for (ch_title, p) in entry.children {
                    raw.push((part_idx, entry.title.clone(), ch_title, p));
                }
                part_idx += 1;
                continue;
            }
            if let Some(p) = entry.page
                && !entry.title.is_empty()
            {
                raw.push((0, String::new(), entry.title, p));
            }
        }
    }

    if raw.is_empty() {
        return vec![ChapterInfo {
            part_index: 0,
            part_title: String::new(),
            title: fallback_title,
            first_page: 0,
            page_count: total_pages,
        }];
    }

    raw.sort_by_key(|r| r.3);
    // Deduplicate chapters starting on the exact same page, keeping the first.
    let mut dedup: Vec<(u32, String, String, u32)> = Vec::with_capacity(raw.len());
    for item in raw {
        if dedup.last().is_some_and(|prev| prev.3 == item.3) {
            continue;
        }
        dedup.push(item);
    }

    // If first chapter starts after page 0 (e.g. Front Matter / Title / TOC), prepend Front Matter.
    let mut chapters = Vec::with_capacity(dedup.len() + 1);
    if dedup[0].3 > 0 {
        chapters.push(ChapterInfo {
            part_index: 0,
            part_title: if has_nested_parts {
                "Front Matter".to_string()
            } else {
                String::new()
            },
            title: "Front Matter & Contents".to_string(),
            first_page: 0,
            page_count: dedup[0].3,
        });
    }

    for i in 0..dedup.len() {
        let (p_idx, part_title, title, first_page) = &dedup[i];
        let end_page = if i + 1 < dedup.len() {
            dedup[i + 1].3
        } else {
            total_pages
        };
        if end_page > *first_page {
            chapters.push(ChapterInfo {
                part_index: if has_nested_parts { *p_idx + 1 } else { 0 },
                part_title: part_title.clone(),
                title: title.clone(),
                first_page: *first_page,
                page_count: end_page - *first_page,
            });
        }
    }

    chapters
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chapter_and_part_heading_classifiers_separate_oreilly_from_nested_parts() {
        assert!(looks_like_chapter_heading("Chapter 1. Trade-Offs in Data Systems Architecture"));
        assert!(looks_like_chapter_heading("1. Introduction"));
        assert!(looks_like_chapter_heading("12. Improving LLM Agents"));
        assert!(!looks_like_chapter_heading("1.1 What Is Evaluation?"));
        assert!(!looks_like_chapter_heading("I. Foundations"));
        assert!(!looks_like_chapter_heading("Fundamentals of Prompting"));

        assert!(looks_like_part_heading("I. Foundations"));
        assert!(looks_like_part_heading("II. The Analyze Phase"));
        assert!(looks_like_part_heading("IV. Production and Improvement"));
        assert!(looks_like_part_heading("Part 1: Preliminaries"));
        assert!(!looks_like_part_heading("1. Introduction"));
        assert!(!looks_like_part_heading("Index"));
    }
}
