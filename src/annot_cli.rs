#![allow(clippy::too_many_arguments)]

use std::fs;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Context, Result};
use clap::Subcommand;
use pdfium_render::prelude::PdfDocument;
use serde::Deserialize;

use crate::annotations::{self, AnnotKind, AnnotStyle, Annotation, HUMAN_LAYER};
use crate::ctl::{self, CtlRequest};
use crate::doc::{self, MatchError};
use crate::layout::{CropBox, NormRect};
use crate::modes::HighlightColor;
use crate::recolor::PixelRect;
use crate::shelf;
use crate::source;
use crate::term_text;

pub const EXIT_ERROR: u8 = 1;
pub const EXIT_NO_MATCH: u8 = 3;
pub const EXIT_AMBIGUOUS: u8 = 4;

const QUOTE_PREVIEW_CHARS: usize = 80;
const NOTE_PREVIEW_CHARS: usize = 120;
const TITLE_CHARS: usize = 120;
const MAX_BATCH_CHARS: usize = 64;
const RECT_PIXEL_SPAN: u32 = 1000;

#[derive(Debug, Clone)]
pub struct CliExit {
    pub code: u8,
    pub json: bool,
    pub body: serde_json::Value,
}

impl CliExit {
    pub fn new(json: bool, code: u8, kind: &str, message: impl Into<String>) -> Self {
        let message: String = message.into();
        Self {
            code,
            json,
            body: serde_json::json!({
                "ok": false,
                "error": kind,
                "message": message,
            }),
        }
    }

    fn with(mut self, key: &str, value: serde_json::Value) -> Self {
        if let Some(map) = self.body.as_object_mut() {
            map.insert(key.to_string(), value);
        }
        self
    }

    pub fn message(&self) -> &str {
        self.body
            .get("message")
            .and_then(|value| value.as_str())
            .unwrap_or("command failed")
    }

    pub fn emit(&self) {
        if self.json {
            let rendered = serde_json::to_string_pretty(&self.body).unwrap_or_default();
            println!("{rendered}");
        } else {
            eprintln!("Error: {}", term_text::sanitize(self.message(), 400));
        }
    }
}

impl std::fmt::Display for CliExit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message())
    }
}

impl std::error::Error for CliExit {}

pub fn exit_no_live_reader(json: bool, message: impl Into<String>) -> anyhow::Error {
    CliExit::new(json, EXIT_NO_MATCH, "no_live_reader", message).into()
}

pub fn exit_error(json: bool, message: impl Into<String>) -> anyhow::Error {
    CliExit::new(json, EXIT_ERROR, "error", message).into()
}

fn error_exit(json: bool, message: impl Into<String>) -> CliExit {
    CliExit::new(json, EXIT_ERROR, "error", message)
}

fn no_match_exit(
    json: bool,
    message: impl Into<String>,
    candidates: Vec<serde_json::Value>,
) -> CliExit {
    CliExit::new(json, EXIT_NO_MATCH, "no_match", message).with("candidates", candidates.into())
}

fn ambiguous_exit(
    json: bool,
    message: impl Into<String>,
    matches: Vec<serde_json::Value>,
) -> CliExit {
    CliExit::new(json, EXIT_AMBIGUOUS, "ambiguous", message).with("matches", matches.into())
}

#[derive(Debug, Subcommand)]
pub enum AnnotAction {
    #[command(about = "List annotations for a target, the active reader, or the whole stack")]
    Ls {
        #[arg(value_name = "TARGET", help = "PDF path, arXiv ID, or URL")]
        target: Option<String>,
        #[arg(long, help = "Use the active document of a running hoja reader")]
        active: bool,
        #[arg(long, help = "Aggregate every document open in this repo's stack")]
        stack: bool,
        #[arg(long, value_name = "AUTHOR", help = "human, agent, or an agent name")]
        by: Option<String>,
        #[arg(
            short = 'p',
            long,
            value_name = "N",
            help = "Only marks on this 1-based page"
        )]
        page: Option<i32>,
        #[arg(long, help = "Machine readable output")]
        json: bool,
        #[arg(long, help = "Markdown export")]
        md: bool,
    },
    #[command(about = "Add a highlight, underline, or note anchored to page text")]
    Add {
        #[arg(value_name = "TARGET", help = "PDF path, arXiv ID, or URL")]
        target: Option<String>,
        #[arg(long, help = "Use the active document of a running hoja reader")]
        active: bool,
        #[arg(long, value_name = "AGENT", help = "Agent name recorded as the author")]
        by: String,
        #[arg(
            long,
            value_name = "STYLE",
            default_value = "highlight",
            help = "highlight or underline"
        )]
        style: String,
        #[arg(
            long,
            value_name = "COLOR",
            default_value = "amber",
            help = "amber, mint, sky, or rose"
        )]
        color: String,
        #[arg(long, value_name = "TEXT", help = "Note body attached to the mark")]
        note: Option<String>,
        #[arg(
            long,
            value_name = "ID",
            help = "Batch id shared by marks from one run"
        )]
        batch: Option<String>,
        #[arg(
            short = 'p',
            long,
            value_name = "N",
            default_value_t = 1,
            help = "1-based page"
        )]
        page: i32,
        #[arg(long = "match", value_name = "PHRASE", help = "Exact phrase to mark")]
        match_phrase: Option<String>,
        #[arg(long, value_name = "PHRASE", help = "Start of a span, use with --to")]
        from: Option<String>,
        #[arg(long, value_name = "PHRASE", help = "End of a span, inclusive")]
        to: Option<String>,
        #[arg(
            long,
            value_name = "K",
            help = "Pick the Kth match when a phrase repeats"
        )]
        occurrence: Option<usize>,
        #[arg(long, help = "Mark every occurrence of --match on the page")]
        all: bool,
        #[arg(
            long,
            value_name = "x0,y0,x1,y1",
            help = "Normalized rect for equations and figures without a text layer"
        )]
        rect: Option<String>,
        #[arg(long, value_name = "PASS", help = "Password for an encrypted PDF")]
        password: Option<String>,
        #[arg(long, help = "Print resolved matches without writing anything")]
        dry_run: bool,
        #[arg(long, help = "Machine readable output")]
        json: bool,
    },
    #[command(about = "Apply a JSON batch of marks atomically, all or nothing")]
    Apply {
        #[arg(value_name = "TARGET", help = "PDF path, arXiv ID, or URL")]
        target: Option<String>,
        #[arg(value_name = "FILE_OR_DASH", help = "Batch file, or - for stdin")]
        input: Option<String>,
        #[arg(long, help = "Use the active document of a running hoja reader")]
        active: bool,
        #[arg(long, value_name = "AGENT", help = "Agent name recorded as the author")]
        by: String,
        #[arg(
            long,
            value_name = "ID",
            help = "Batch id shared by every applied mark"
        )]
        batch: Option<String>,
        #[arg(long, value_name = "PASS", help = "Password for an encrypted PDF")]
        password: Option<String>,
        #[arg(
            long,
            help = "Validate and resolve every item without writing anything"
        )]
        dry_run: bool,
        #[arg(long, help = "Machine readable output")]
        json: bool,
    },
    #[command(about = "Remove marks by id from your own agent layer")]
    Rm {
        #[arg(
            value_name = "ID|TARGET",
            required = true,
            help = "Numeric ids, optionally preceded by a target"
        )]
        values: Vec<String>,
        #[arg(long, help = "Use the active document of a running hoja reader")]
        active: bool,
        #[arg(long, value_name = "AGENT", help = "Agent name owning the marks")]
        by: String,
        #[arg(long, help = "Machine readable output")]
        json: bool,
    },
    #[command(about = "Rewrite the note body of one of your marks")]
    Note {
        #[arg(
            value_name = "ID|TARGET",
            required = true,
            help = "Mark id and the new note text, optionally preceded by a target"
        )]
        values: Vec<String>,
        #[arg(long, help = "Use the active document of a running hoja reader")]
        active: bool,
        #[arg(long, value_name = "AGENT", help = "Agent name owning the marks")]
        by: String,
        #[arg(long, help = "Machine readable output")]
        json: bool,
    },
    #[command(about = "Clear your agent layer, or every agent layer with --by agent")]
    Clear {
        #[arg(value_name = "TARGET", help = "PDF path, arXiv ID, or URL")]
        target: Option<String>,
        #[arg(long, help = "Use the active document of a running hoja reader")]
        active: bool,
        #[arg(
            long,
            value_name = "AGENT",
            help = "Agent name, or agent for every agent layer"
        )]
        by: String,
        #[arg(long, value_name = "ID", help = "Only clear marks from this batch")]
        batch: Option<String>,
        #[arg(long, help = "Machine readable output")]
        json: bool,
    },
    #[command(about = "Export annotations as an Obsidian friendly markdown note")]
    Export {
        #[arg(value_name = "TARGET", help = "PDF path, arXiv ID, or URL")]
        target: Option<String>,
        #[arg(long, help = "Target the active document in the live reader")]
        active: bool,
        #[arg(long, help = "Include Obsidian YAML frontmatter")]
        obsidian: bool,
        #[arg(
            short = 'o',
            long,
            help = "Write markdown output to a private file (0600)"
        )]
        output: Option<PathBuf>,
        #[arg(long, help = "Include agent annotation layers in the export")]
        include_agent: bool,
        #[arg(long, help = "Overwrite an existing regular file at --output")]
        force: bool,
        #[arg(long, help = "Emit JSON metadata summary")]
        json: bool,
    },
    #[command(about = "List recent annotations across all PDFs (resolving Hoja.app workspaces)")]
    Recent {
        #[arg(long, value_name = "N", help = "Only marks updated within the last N days")]
        days: Option<u64>,
        #[arg(long, value_name = "N", default_value_t = 50, help = "Maximum marks to return (0 = unlimited)")]
        limit: usize,
        #[arg(long, value_name = "AUTHOR", help = "human, agent, or an agent name")]
        by: Option<String>,
        #[arg(long, help = "Machine readable output")]
        json: bool,
        #[arg(long, help = "Markdown review list")]
        md: bool,
    },
}

pub fn run(action: AnnotAction) -> Result<()> {
    match action {
        AnnotAction::Ls {
            target,
            active,
            stack,
            by,
            page,
            json,
            md,
        } => run_ls(LsOptions {
            target,
            active,
            stack,
            by,
            page,
            json,
            md,
        }),
        AnnotAction::Add {
            target,
            active,
            by,
            style,
            color,
            note,
            batch,
            page,
            match_phrase,
            from,
            to,
            occurrence,
            all,
            rect,
            password,
            dry_run,
            json,
        } => run_add(AddOptions {
            target,
            active,
            by,
            style,
            color,
            note,
            batch,
            page,
            match_phrase,
            from,
            to,
            occurrence,
            all,
            rect,
            password,
            dry_run,
            json,
        }),
        AnnotAction::Apply {
            target,
            input,
            active,
            by,
            batch,
            password,
            dry_run,
            json,
        } => run_apply(ApplyOptions {
            target,
            input,
            active,
            by,
            batch,
            password,
            dry_run,
            json,
        }),
        AnnotAction::Rm {
            values,
            active,
            by,
            json,
        } => run_rm(&values, active, &by, json),
        AnnotAction::Note {
            values,
            active,
            by,
            json,
        } => run_note(&values, active, &by, json),
        AnnotAction::Clear {
            target,
            active,
            by,
            batch,
            json,
        } => run_clear(target.as_deref(), active, &by, batch.as_deref(), json),
        AnnotAction::Export {
            target,
            active,
            obsidian,
            output,
            include_agent,
            force,
            json,
        } => run_export(ExportRequest {
            target,
            active,
            obsidian,
            output,
            include_agent,
            force,
            json,
        }),
        AnnotAction::Recent {
            days,
            limit,
            by,
            json,
            md,
        } => run_recent(RecentOptions {
            days,
            limit,
            by,
            json,
            md,
        }),
    }
}

pub fn existing_run_dir() -> Option<PathBuf> {
    let base = dirs::cache_dir()?;
    let dir = base.join("hoja").join("run");
    dir.is_dir().then_some(dir)
}

struct Ctx {
    annot_dir: PathBuf,
    run_dir: Option<PathBuf>,
}

impl Ctx {
    fn from_env() -> Result<Self> {
        Ok(Self {
            annot_dir: annotations::annotations_dir()?,
            run_dir: existing_run_dir(),
        })
    }

    fn notify(&self, doc_key: &str, by: &str) {
        if let Some(run_dir) = &self.run_dir {
            ctl::notify_reload_all(run_dir, Some(doc_key), Some(by));
        }
    }
}

#[derive(Debug, Clone)]
struct TargetDoc {
    state_key: String,
    display_title: String,
    pdf_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy)]
struct ResolveSpec<'a> {
    target: Option<&'a str>,
    active: bool,
    stack: bool,
}

fn resolve_targets(
    spec: ResolveSpec<'_>,
    run_dir: Option<&Path>,
    cwd: &Path,
    json: bool,
) -> Result<Vec<TargetDoc>> {
    if spec.active && spec.stack {
        return Err(error_exit(json, "--active and --stack cannot be combined").into());
    }

    if spec.stack {
        if let Some(status) = live_status(run_dir, cwd) {
            let docs = stack_docs(&status);
            if !docs.is_empty() {
                return Ok(docs);
            }
        }
        let dir = shelf::stacks_dir().map_err(|err| error_exit(json, format!("{err:#}")))?;
        let key = shelf::stack_key_for_dir(cwd);
        let store = shelf::load_stack(&dir, &key);
        let docs: Vec<TargetDoc> = store
            .open_targets
            .iter()
            .map(|target| TargetDoc {
                state_key: target.clone(),
                display_title: title_for_target(target),
                pdf_path: path_if_file(target),
            })
            .collect();
        if docs.is_empty() {
            return Err(no_match_exit(
                json,
                "no documents are open in this stack; open a paper with hoja first",
                Vec::new(),
            )
            .into());
        }
        return Ok(docs);
    }

    if let Some(target) = spec.target.map(str::trim).filter(|v| !v.is_empty()) {
        let resolved = source::resolve_source(target)
            .map_err(|err| error_exit(json, format!("could not resolve {target}: {err:#}")))?;
        return Ok(vec![TargetDoc {
            state_key: resolved.state_key,
            display_title: resolved.display_title,
            pdf_path: Some(resolved.pdf_path),
        }]);
    }

    let status = live_status(run_dir, cwd).ok_or_else(|| {
        CliExit::new(
            json,
            EXIT_NO_MATCH,
            "no_live_reader",
            "no live hoja reader for this directory; pass a target or start hoja first",
        )
    })?;
    let doc = active_doc(&status).ok_or_else(|| {
        CliExit::new(
            json,
            EXIT_NO_MATCH,
            "no_live_reader",
            "the running reader did not report an active document",
        )
    })?;
    Ok(vec![doc])
}

fn live_status(run_dir: Option<&Path>, cwd: &Path) -> Option<serde_json::Value> {
    let run_dir = run_dir?;
    let reader = ctl::resolve_target_reader(run_dir, None, None, cwd)?;
    let response = ctl::send_request_to_pid(run_dir, reader.pid, &CtlRequest::Status).ok()?;
    if !response.ok {
        return None;
    }
    let mut data = response.data.unwrap_or_else(|| serde_json::json!({}));
    if let Some(map) = data.as_object_mut() {
        map.entry("pid").or_insert(serde_json::json!(reader.pid));
        map.entry("stack_key")
            .or_insert(serde_json::json!(reader.stack_key));
        map.entry("stack_name")
            .or_insert(serde_json::json!(reader.stack_name));
        map.entry("active_title")
            .or_insert(serde_json::json!(reader.active_title));
    }
    Some(data)
}

fn active_doc(status: &serde_json::Value) -> Option<TargetDoc> {
    let fallback_title = status
        .get("active_title")
        .and_then(|value| value.as_str())
        .map(str::to_string);
    if let Some(active) = status.get("active")
        && let Some(doc) = doc_from_json(active, fallback_title.as_deref())
    {
        return Some(doc);
    }
    if let Some(key) = status.get("state_key").and_then(|value| value.as_str()) {
        return doc_from_json(&serde_json::json!(key), fallback_title.as_deref());
    }
    let active_id = status.get("active").and_then(|value| value.as_str())?;
    stack_docs(status)
        .into_iter()
        .find(|doc| doc.state_key == active_id)
}

fn stack_docs(status: &serde_json::Value) -> Vec<TargetDoc> {
    status
        .get("docs")
        .and_then(|docs| docs.as_array())
        .map(|docs| {
            docs.iter()
                .filter_map(|doc| doc_from_json(doc, None))
                .collect()
        })
        .unwrap_or_default()
}

fn doc_from_json(value: &serde_json::Value, fallback_title: Option<&str>) -> Option<TargetDoc> {
    if let Some(text) = value.as_str() {
        return Some(TargetDoc {
            state_key: text.to_string(),
            display_title: fallback_title
                .map(str::to_string)
                .unwrap_or_else(|| title_for_target(text)),
            pdf_path: path_if_file(text),
        });
    }
    let object = value.as_object()?;
    let state_key = ["state_key", "doc_key", "source", "id"]
        .iter()
        .find_map(|key| object.get(*key).and_then(|value| value.as_str()))
        .map(str::to_string)?;
    let display_title = ["display_title", "title"]
        .iter()
        .find_map(|key| object.get(*key).and_then(|value| value.as_str()))
        .map(str::to_string)
        .or_else(|| fallback_title.map(str::to_string))
        .unwrap_or_else(|| title_for_target(&state_key));
    let pdf_path = ["pdf_path", "path", "source"]
        .iter()
        .find_map(|key| object.get(*key).and_then(|value| value.as_str()))
        .and_then(path_if_file)
        .or_else(|| path_if_file(&state_key));
    Some(TargetDoc {
        state_key,
        display_title,
        pdf_path,
    })
}

fn path_if_file(raw: &str) -> Option<PathBuf> {
    let path = PathBuf::from(raw);
    path.is_file().then_some(path)
}

fn title_for_target(target: &str) -> String {
    if let Some(id) = target.strip_prefix("arxiv:") {
        return format!("arXiv:{id}");
    }
    Path::new(target)
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| term_text::sanitize(name, TITLE_CHARS))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| term_text::sanitize(target, TITLE_CHARS))
}

fn cwd() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn password_or_env(explicit: Option<&str>) -> Option<String> {
    explicit.map(str::to_string).or_else(|| {
        std::env::var("HOJA_PDF_PASSWORD")
            .ok()
            .filter(|value| !value.is_empty())
    })
}

fn shared_engine() -> Result<&'static doc::PdfEngine> {
    static ENGINE: OnceLock<std::result::Result<doc::PdfEngine, String>> = OnceLock::new();
    match ENGINE.get_or_init(|| doc::PdfEngine::load().map_err(|err| format!("{err:#}"))) {
        Ok(engine) => Ok(engine),
        Err(message) => Err(anyhow::anyhow!("{message}")),
    }
}

struct LsOptions {
    target: Option<String>,
    active: bool,
    stack: bool,
    by: Option<String>,
    page: Option<i32>,
    json: bool,
    md: bool,
}

enum ByFilter {
    All,
    Human,
    Agents,
    Layer(String),
}

impl ByFilter {
    fn accepts(&self, layer: &str) -> bool {
        match self {
            Self::All => true,
            Self::Human => layer == HUMAN_LAYER,
            Self::Agents => layer != HUMAN_LAYER,
            Self::Layer(wanted) => layer == wanted,
        }
    }
}

fn parse_by_filter(by: Option<&str>, json: bool) -> Result<ByFilter> {
    let Some(raw) = by.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(ByFilter::All);
    };
    let lowered = raw.to_ascii_lowercase();
    if lowered == HUMAN_LAYER {
        return Ok(ByFilter::Human);
    }
    if lowered == "agent" || lowered == "agents" {
        return Ok(ByFilter::Agents);
    }
    let layer = annotations::validate_agent_author(raw)
        .map_err(|err| error_exit(json, format!("{err:#}")))?;
    Ok(ByFilter::Layer(layer))
}

fn collect_items(
    ctx: &Ctx,
    doc_key: &str,
    filter: &ByFilter,
    page: Option<i32>,
) -> Vec<(String, Annotation)> {
    let (human, layers, warnings) = annotations::load_all_layers(&ctx.annot_dir, doc_key);
    for warning in warnings {
        eprintln!("warning: {}", term_text::sanitize(&warning, 200));
    }
    let mut items: Vec<(String, Annotation)> = Vec::new();
    if filter.accepts(HUMAN_LAYER) {
        for item in human.items {
            items.push((HUMAN_LAYER.to_string(), item));
        }
    }
    for (layer, store) in layers {
        if !filter.accepts(&layer) {
            continue;
        }
        for item in store.items {
            items.push((layer.clone(), item));
        }
    }
    if let Some(page) = page {
        let index = page - 1;
        items.retain(|(_, item)| item.page == index);
    }
    items.sort_by(|(a_layer, a), (b_layer, b)| {
        let a_rect = a.norm_rect().unwrap_or(ZERO_RECT);
        let b_rect = b.norm_rect().unwrap_or(ZERO_RECT);
        a.page
            .cmp(&b.page)
            .then_with(|| a_rect.y0.total_cmp(&b_rect.y0))
            .then_with(|| a_rect.x0.total_cmp(&b_rect.x0))
            .then_with(|| a.id.cmp(&b.id))
            .then_with(|| a_layer.cmp(b_layer))
    });
    items
}

const ZERO_RECT: NormRect = NormRect {
    x0: 0.0,
    y0: 0.0,
    x1: 0.0,
    y1: 0.0,
};

fn mark_tag(annotation: &Annotation) -> &'static str {
    match (annotation.kind, annotation.style) {
        (AnnotKind::Note, _) => "NOTE",
        (AnnotKind::Highlight, AnnotStyle::Highlight) => "HL",
        (AnnotKind::Highlight, AnnotStyle::Underline) => "UL",
    }
}

fn kind_name(kind: AnnotKind) -> &'static str {
    match kind {
        AnnotKind::Highlight => "highlight",
        AnnotKind::Note => "note",
    }
}

fn item_json(layer: &str, annotation: &Annotation) -> serde_json::Value {
    serde_json::json!({
        "id": annotation.id,
        "ref": format!("{layer}:{}", annotation.id),
        "page": annotation.page + 1,
        "kind": kind_name(annotation.kind),
        "style": annotation.style.as_str(),
        "author": annotation.author,
        "color": annotation.color,
        "batch": annotation.batch,
        "rect": annotation.rect,
        "rects": annotation.rects,
        "quote": annotation.quote,
        "note": annotation.note,
        "created_ms": annotation.created_ms,
        "updated_ms": annotation.updated_ms,
    })
}

fn human_line(layer: &str, annotation: &Annotation) -> String {
    let quote = term_text::sanitize(&annotation.quote, QUOTE_PREVIEW_CHARS);
    let mut line = format!(
        "{layer}:{}  p{}  {}  {}",
        annotation.id,
        annotation.page + 1,
        mark_tag(annotation),
        annotation.color
    );
    if !quote.is_empty() {
        line.push_str(&format!("  \"{quote}\""));
    }
    if !annotation.note.is_empty() {
        line.push_str(&format!(
            "  note: {}",
            term_text::sanitize(&annotation.note, NOTE_PREVIEW_CHARS)
        ));
    }
    line
}

fn markdown_doc(title: &str, items: &[(String, Annotation)]) -> String {
    let mut out = format!(
        "# Annotations: {}\n",
        term_text::sanitize(title, TITLE_CHARS)
    );
    let mut last_page = None;
    for (layer, annotation) in items {
        if last_page != Some(annotation.page) {
            out.push_str(&format!("\n## Page {}\n\n", annotation.page + 1));
            last_page = Some(annotation.page);
        }
        let head = format!(
            "**{} {}** (by {layer})",
            mark_tag(annotation),
            annotation.color
        );
        let note = term_text::sanitize(&annotation.note, NOTE_PREVIEW_CHARS);
        if annotation.kind == AnnotKind::Note || !note.is_empty() {
            out.push_str(&format!("- {head} {note}\n"));
        } else {
            let quote = term_text::sanitize(&annotation.quote, QUOTE_PREVIEW_CHARS);
            out.push_str(&format!("- {head} > {quote}\n"));
        }
    }
    out
}

fn run_ls(opts: LsOptions) -> Result<()> {
    if opts.json && opts.md {
        return Err(error_exit(true, "--json and --md cannot be combined").into());
    }
    let ctx = Ctx::from_env()?;
    let filter = parse_by_filter(opts.by.as_deref(), opts.json)?;
    let targets = resolve_targets(
        ResolveSpec {
            target: opts.target.as_deref(),
            active: opts.active,
            stack: opts.stack,
        },
        ctx.run_dir.as_deref(),
        &cwd(),
        opts.json,
    )?;

    let mut docs: Vec<(String, Vec<(String, Annotation)>)> = Vec::new();
    for target in &targets {
        let items = collect_items(&ctx, &target.state_key, &filter, opts.page);
        docs.push((target.display_title.clone(), items));
    }
    let total: usize = docs.iter().map(|(_, items)| items.len()).sum();

    if opts.json {
        if docs.len() == 1 {
            let (title, items) = &docs[0];
            let payload = serde_json::json!({
                "doc": title,
                "count": items.len(),
                "items": items
                    .iter()
                    .map(|(layer, item)| item_json(layer, item))
                    .collect::<Vec<_>>(),
            });
            println!("{}", serde_json::to_string_pretty(&payload)?);
        } else {
            let rendered: Vec<serde_json::Value> = docs
                .iter()
                .map(|(title, items)| {
                    serde_json::json!({
                        "doc": title,
                        "count": items.len(),
                        "items": items
                            .iter()
                            .map(|(layer, item)| item_json(layer, item))
                            .collect::<Vec<_>>(),
                    })
                })
                .collect();
            let payload = serde_json::json!({"count": total, "docs": rendered});
            println!("{}", serde_json::to_string_pretty(&payload)?);
        }
        return Ok(());
    }

    if opts.md {
        for (index, (title, items)) in docs.iter().enumerate() {
            if index > 0 {
                println!();
            }
            print!("{}", markdown_doc(title, items));
        }
        return Ok(());
    }

    let multiple = docs.len() > 1;
    for (title, items) in &docs {
        if multiple {
            println!("== {} ==", term_text::sanitize(title, TITLE_CHARS));
        }
        for (layer, annotation) in items {
            println!("{}", human_line(layer, annotation));
        }
    }
    if total == 0 {
        eprintln!("no annotations matched");
    }
    Ok(())
}

struct RecentOptions {
    days: Option<u64>,
    limit: usize,
    by: Option<String>,
    json: bool,
    md: bool,
}

#[derive(Debug, Clone)]
struct WorkspaceDocMeta {
    title: String,
    pdf_path: Option<String>,
    workspaces: Vec<String>,
}

#[derive(Debug, Clone)]
struct RecentDocMeta {
    doc_hash: String,
    title: String,
    pdf_path: Option<String>,
    workspaces: Vec<String>,
}

struct RecentEntry {
    doc: std::sync::Arc<RecentDocMeta>,
    layer: String,
    annotation: Annotation,
}

fn read_regular_file_bounded(path: &Path, max_bytes: u64) -> Option<String> {
    use std::io::Read;
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = opts.open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.file_type().is_file() || meta.len() > max_bytes {
        return None;
    }
    let mut raw = Vec::with_capacity(meta.len().min(64 * 1024) as usize);
    file.take(max_bytes + 1).read_to_end(&mut raw).ok()?;
    if raw.len() as u64 > max_bytes {
        return None;
    }
    String::from_utf8(raw).ok()
}

fn canonical_color_name(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "amber" => Some("amber"),
        "mint" => Some("mint"),
        "sky" => Some("sky"),
        "rose" => Some("rose"),
        _ => None,
    }
}

fn recent_order(a: &RecentEntry, b: &RecentEntry) -> std::cmp::Ordering {
    let ats = a.annotation.updated_ms.max(a.annotation.created_ms);
    let bts = b.annotation.updated_ms.max(b.annotation.created_ms);
    bts.cmp(&ats)
        .then_with(|| a.doc.doc_hash.cmp(&b.doc.doc_hash))
        .then_with(|| b.annotation.id.cmp(&a.annotation.id))
}

struct WorstFirst(RecentEntry);

impl PartialEq for WorstFirst {
    fn eq(&self, other: &Self) -> bool {
        recent_order(&self.0, &other.0) == std::cmp::Ordering::Equal
    }
}
impl Eq for WorstFirst {}
impl PartialOrd for WorstFirst {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for WorstFirst {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        // Max-heap on "worse" entries so `.peek()` is the entry to evict when keeping top-N.
        recent_order(&self.0, &other.0)
    }
}

fn load_workspace_meta_by_hash(annot_dir: &Path) -> std::collections::HashMap<String, WorkspaceDocMeta> {
    use std::collections::HashMap;
    let mut map: HashMap<String, WorkspaceDocMeta> = HashMap::new();
    let Some(parent) = annot_dir.parent() else {
        return map;
    };
    let ws_path = parent.join("workspaces.json");
    let Some(raw) = read_regular_file_bounded(&ws_path, 8 * 1024 * 1024) else {
        return map;
    };
    let Ok(root) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return map;
    };

    let mut doc_workspaces: HashMap<String, Vec<String>> = HashMap::new();
    if let Some(ws_arr) = root.get("workspaces").and_then(|v| v.as_array()) {
        for ws in ws_arr {
            let ws_name = ws
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if ws_name.is_empty() {
                continue;
            }
            if let Some(ids) = ws.get("documentIDs").and_then(|v| v.as_array()) {
                for id_val in ids {
                    if let Some(doc_id) = id_val.as_str() {
                        doc_workspaces
                            .entry(doc_id.to_string())
                            .or_default()
                            .push(ws_name.clone());
                    }
                }
            }
        }
    }

    if let Some(docs_obj) = root.get("documents").and_then(|v| v.as_object()) {
        for (doc_id, doc_val) in docs_obj {
            let title = doc_val
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let pdf_path = doc_val
                .get("pdfPath")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let workspaces = doc_workspaces.get(doc_id).cloned().unwrap_or_default();
            if let Some(ref p) = pdf_path {
                let entry = WorkspaceDocMeta {
                    title: title.clone(),
                    pdf_path: Some(p.clone()),
                    workspaces: workspaces.clone(),
                };
                map.insert(annotations::doc_hash(p), entry.clone());
                if let Ok(canon) = fs::canonicalize(p) {
                    let canon_str = canon.to_string_lossy().to_string();
                    map.insert(annotations::doc_hash(&canon_str), entry);
                }
            }
        }
    }
    map
}

fn parse_annotation_filename(name: &str) -> Option<(String, String)> {
    let stem = name.strip_suffix(".json")?;
    if stem.contains(".corrupt-") {
        return None;
    }
    if let Some((hash, layer)) = stem.split_once('.') {
        if hash.len() == 16
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && !layer.contains('.')
            && annotations::validate_agent_author(layer).is_ok()
        {
            return Some((hash.to_ascii_lowercase(), layer.to_string()));
        }
        return None;
    }
    if stem.len() == 16 && stem.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some((stem.to_ascii_lowercase(), HUMAN_LAYER.to_string()));
    }
    None
}

fn collect_recent_entries(
    annot_dir: &Path,
    filter: &ByFilter,
    days: Option<u64>,
    limit: usize,
    now_ms: u64,
) -> Vec<RecentEntry> {
    use std::collections::BinaryHeap;
    use std::sync::Arc;

    let ws_meta = load_workspace_meta_by_hash(annot_dir);
    let cutoff_ms = days.map(|d| now_ms.saturating_sub(d.saturating_mul(86_400_000)));
    let Ok(dir_meta) = fs::symlink_metadata(annot_dir) else {
        return Vec::new();
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        return Vec::new();
    }
    let Ok(dir_iter) = fs::read_dir(annot_dir) else {
        return Vec::new();
    };

    let mut unbounded: Vec<RecentEntry> = Vec::new();
    let mut bounded: BinaryHeap<WorstFirst> = if limit > 0 {
        BinaryHeap::with_capacity(limit.min(4096) + 1)
    } else {
        BinaryHeap::new()
    };

    for entry in dir_iter.filter_map(|e| e.ok()) {
        let path = entry.path();
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some((hash, layer)) = parse_annotation_filename(fname) else {
            continue;
        };
        if !filter.accepts(&layer) {
            continue;
        }
        let Some(raw) = read_regular_file_bounded(&path, annotations::MAX_STORE_BYTES) else {
            continue;
        };
        let Ok(store) = serde_json::from_str::<annotations::AnnotationStore>(&raw) else {
            continue;
        };
        // Reject unsupported schema versions (e.g. future v3+) instead of misparsing fields.
        if store.version != annotations::STORE_VERSION {
            continue;
        }
        let wm = ws_meta.get(&hash);
        let title = wm
            .map(|m| m.title.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| {
                if store.title.is_empty() {
                    hash.clone()
                } else {
                    store.title.clone()
                }
            });
        let doc_meta = Arc::new(RecentDocMeta {
            doc_hash: hash,
            title,
            pdf_path: wm.and_then(|m| m.pdf_path.clone()),
            workspaces: wm.map(|m| m.workspaces.clone()).unwrap_or_default(),
        });

        for mut item in store.items {
            // Strict record validation: non-negative displayable page + canonical color enum.
            if item.page < 0 || item.page >= i32::MAX {
                continue;
            }
            let Some(valid_color) = canonical_color_name(&item.color) else {
                continue;
            };
            item.color = valid_color.to_string();
            item.author = layer.clone();
            let ts = item.updated_ms.max(item.created_ms);
            if let Some(min_ts) = cutoff_ms
                && ts < min_ts
            {
                continue;
            }
            let rec = RecentEntry {
                doc: Arc::clone(&doc_meta),
                layer: layer.clone(),
                annotation: item,
            };
            if limit > 0 {
                if bounded.len() < limit {
                    bounded.push(WorstFirst(rec));
                } else if let Some(worst) = bounded.peek()
                    && recent_order(&rec, &worst.0) == std::cmp::Ordering::Less
                {
                    bounded.pop();
                    bounded.push(WorstFirst(rec));
                }
            } else {
                unbounded.push(rec);
            }
        }
    }

    let mut out: Vec<RecentEntry> = if limit > 0 {
        bounded.into_iter().map(|w| w.0).collect()
    } else {
        unbounded
    };
    out.sort_by(recent_order);
    out
}

fn run_recent(opts: RecentOptions) -> Result<()> {
    if opts.json && opts.md {
        return Err(error_exit(true, "--json and --md cannot be combined").into());
    }
    let ctx = Ctx::from_env()?;
    let filter = parse_by_filter(opts.by.as_deref(), opts.json)?;
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let entries = collect_recent_entries(&ctx.annot_dir, &filter, opts.days, opts.limit, now_ms);

    if opts.json {
        let items: Vec<serde_json::Value> = entries
            .iter()
            .map(|e| {
                let page_one_based = u64::try_from(e.annotation.page).unwrap_or(0) + 1;
                serde_json::json!({
                    "id": e.annotation.id,
                    "ref": format!("{}:{}", e.layer, e.annotation.id),
                    "doc_hash": e.doc.doc_hash,
                    "title": e.doc.title,
                    "pdf_path": e.doc.pdf_path,
                    "workspaces": e.doc.workspaces,
                    "page": page_one_based,
                    "kind": kind_name(e.annotation.kind),
                    "style": e.annotation.style.as_str(),
                    "author": e.layer,
                    "color": e.annotation.color,
                    "quote": e.annotation.quote,
                    "note": e.annotation.note,
                    "created_ms": e.annotation.created_ms,
                    "updated_ms": e.annotation.updated_ms,
                })
            })
            .collect();
        let body = serde_json::json!({
            "ok": true,
            "count": items.len(),
            "days": opts.days,
            "items": items,
        });
        println!("{}", serde_json::to_string_pretty(&body)?);
        return Ok(());
    }

    if opts.md {
        println!("# Recent Annotations\n");
        for e in &entries {
            let title = term_text::sanitize(&e.doc.title, TITLE_CHARS);
            let quote = term_text::sanitize(&e.annotation.quote, QUOTE_PREVIEW_CHARS);
            let note = term_text::sanitize(&e.annotation.note, NOTE_PREVIEW_CHARS);
            let page_one_based = u64::try_from(e.annotation.page).unwrap_or(0) + 1;
            let loc = format!("{title}, p. {page_one_based}");
            if !quote.is_empty() && !note.is_empty() {
                println!("- **\"{quote}\"** ({loc}, {}) - {note}", e.annotation.color);
            } else if !quote.is_empty() {
                println!("- **\"{quote}\"** ({loc}, {})", e.annotation.color);
            } else {
                println!("- {note} ({loc}, {})", e.annotation.color);
            }
        }
        return Ok(());
    }

    for e in &entries {
        let title = term_text::sanitize(&e.doc.title, 40);
        println!("[{title}] {}", human_line(&e.layer, &e.annotation));
    }
    if entries.is_empty() {
        eprintln!("no recent annotations matched");
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct AddSpec {
    by: String,
    style: String,
    color: String,
    note: String,
    batch: Option<String>,
    page: i32,
    match_phrase: Option<String>,
    from: Option<String>,
    to: Option<String>,
    occurrence: Option<usize>,
    all: bool,
    rect: Option<String>,
}

#[derive(Debug, Clone)]
enum GeometrySpec {
    Match {
        phrase: String,
        occurrence: Option<usize>,
        all: bool,
    },
    Span {
        from: String,
        to: String,
    },
    Rect(NormRect),
}

#[derive(Debug, Clone)]
struct ValidatedSpec {
    author: String,
    style: AnnotStyle,
    color: HighlightColor,
    note: String,
    batch: Option<String>,
    page: i32,
    geometry: GeometrySpec,
}

fn parse_rect_arg(raw: &str, json: bool) -> Result<NormRect, CliExit> {
    let parts: Vec<&str> = raw
        .split([',', ' '])
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() != 4 {
        return Err(error_exit(
            json,
            format!("--rect needs 4 comma separated floats, got '{raw}'"),
        ));
    }
    let mut values = [0f32; 4];
    for (slot, part) in values.iter_mut().zip(parts) {
        *slot = part
            .parse::<f32>()
            .map_err(|_| error_exit(json, format!("--rect value '{part}' is not a number")))?;
    }
    NormRect::new_clamped(values[0], values[1], values[2], values[3]).ok_or_else(|| {
        error_exit(
            json,
            "--rect coordinates must be finite normalized values such as 0.1,0.2,0.6,0.24",
        )
    })
}

fn validate_spec(spec: &AddSpec, json: bool) -> Result<ValidatedSpec, CliExit> {
    let author = annotations::validate_agent_author(&spec.by)
        .map_err(|err| error_exit(json, format!("{err:#}")))?;
    let style = AnnotStyle::parse_strict(&spec.style)
        .map_err(|err| error_exit(json, format!("{err:#}")))?;
    let color = annotations::parse_color_strict(&spec.color)
        .map_err(|err| error_exit(json, format!("{err:#}")))?;
    if spec.page < 1 {
        return Err(error_exit(
            json,
            format!("page {} is invalid; pages start at 1", spec.page),
        ));
    }

    let has_match = spec
        .match_phrase
        .as_deref()
        .map(str::trim)
        .is_some_and(|value| !value.is_empty());
    let has_span = spec.from.is_some() || spec.to.is_some();
    let has_rect = spec
        .rect
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty());
    let chosen = [has_match, has_span, has_rect]
        .iter()
        .filter(|v| **v)
        .count();
    if chosen == 0 {
        return Err(error_exit(
            json,
            "nothing to mark; pass --match, --from with --to, or --rect",
        ));
    }
    if chosen > 1 {
        return Err(error_exit(
            json,
            "--match, --from/--to, and --rect cannot be combined",
        ));
    }

    let geometry = if has_match {
        if spec.all && spec.occurrence.is_some() {
            return Err(error_exit(
                json,
                "--all and --occurrence cannot be combined",
            ));
        }
        GeometrySpec::Match {
            phrase: spec.match_phrase.clone().unwrap_or_default(),
            occurrence: spec.occurrence,
            all: spec.all,
        }
    } else if has_span {
        let (Some(from), Some(to)) = (spec.from.clone(), spec.to.clone()) else {
            return Err(error_exit(json, "--from and --to must be used together"));
        };
        GeometrySpec::Span { from, to }
    } else {
        let raw = spec.rect.as_deref().unwrap_or_default();
        GeometrySpec::Rect(parse_rect_arg(raw, json)?)
    };

    let batch = spec
        .batch
        .as_deref()
        .map(|value| term_text::sanitize(value, MAX_BATCH_CHARS))
        .filter(|value| !value.is_empty());

    Ok(ValidatedSpec {
        author,
        style,
        color,
        note: spec.note.trim().to_string(),
        batch,
        page: spec.page,
        geometry,
    })
}

fn kind_for(validated: &ValidatedSpec) -> AnnotKind {
    if validated.note.is_empty() {
        AnnotKind::Highlight
    } else {
        AnnotKind::Note
    }
}

#[derive(Debug, Clone)]
struct MarkGeometry {
    page: i32,
    rect: NormRect,
    rects: Vec<NormRect>,
    quote: String,
}

fn rect_array(rect: &NormRect) -> [f32; 4] {
    [rect.x0, rect.y0, rect.x1, rect.y1]
}

fn resolve_geometry(
    pdf: &PdfDocument<'_>,
    validated: &ValidatedSpec,
    json: bool,
) -> Result<Vec<MarkGeometry>, CliExit> {
    let total = pdf.pages().len();
    if validated.page < 1 || validated.page > total {
        return Err(error_exit(
            json,
            format!(
                "page {} is out of range (document has {total} pages)",
                validated.page
            ),
        ));
    }
    match &validated.geometry {
        GeometrySpec::Match {
            phrase,
            occurrence,
            all,
        } => {
            let matches = doc::resolve_text_match(pdf, validated.page, phrase, *occurrence, *all)
                .map_err(|err| match_error_exit(json, err))?;
            let mut out = Vec::new();
            for found in matches {
                let rect = doc::bounding_norm_rect(&found.rects).ok_or_else(|| {
                    no_match_exit(
                        json,
                        format!("matched '{phrase}' but produced no glyph rects"),
                        Vec::new(),
                    )
                })?;
                out.push(MarkGeometry {
                    page: found.page,
                    rect,
                    rects: found.rects,
                    quote: found.quote,
                });
            }
            Ok(out)
        }
        GeometrySpec::Span { from, to } => {
            let found = doc::resolve_text_span(pdf, validated.page, from, to)
                .map_err(|err| match_error_exit(json, err))?;
            let rect = doc::bounding_norm_rect(&found.rects).ok_or_else(|| {
                no_match_exit(
                    json,
                    format!("span '{from}' to '{to}' produced no glyph rects"),
                    Vec::new(),
                )
            })?;
            Ok(vec![MarkGeometry {
                page: found.page,
                rect,
                rects: found.rects,
                quote: found.quote,
            }])
        }
        GeometrySpec::Rect(rect) => {
            let span = RECT_PIXEL_SPAN as f32;
            let pixel = PixelRect {
                x: (rect.x0 * span).round().clamp(0.0, span) as u32,
                y: (rect.y0 * span).round().clamp(0.0, span) as u32,
                w: (((rect.x1 - rect.x0) * span).round() as u32).max(1),
                h: (((rect.y1 - rect.y0) * span).round() as u32).max(1),
            };
            let quote = doc::extract_text_in_cropped_rect(
                pdf,
                validated.page - 1,
                CropBox::full(),
                RECT_PIXEL_SPAN,
                RECT_PIXEL_SPAN,
                pixel,
            )
            .unwrap_or_default();
            Ok(vec![MarkGeometry {
                page: validated.page - 1,
                rect: *rect,
                rects: vec![*rect],
                quote,
            }])
        }
    }
}

fn match_error_exit(json: bool, err: MatchError) -> CliExit {
    match err {
        MatchError::NoMatch { candidates } => {
            let hints: Vec<String> = candidates
                .iter()
                .map(|(_, text)| term_text::sanitize(text, QUOTE_PREVIEW_CHARS))
                .collect();
            let payload: Vec<serde_json::Value> = candidates
                .iter()
                .map(|(page, text)| {
                    serde_json::json!({
                        "page": page + 1,
                        "text": term_text::sanitize(text, QUOTE_PREVIEW_CHARS),
                    })
                })
                .collect();
            let message = if hints.is_empty() {
                "no match on the page".to_string()
            } else {
                format!("no match on the page; closest text: {}", hints.join(" | "))
            };
            no_match_exit(json, message, payload)
        }
        MatchError::Ambiguous { matches } => {
            let payload: Vec<serde_json::Value> = matches
                .iter()
                .enumerate()
                .map(|(index, found)| {
                    serde_json::json!({
                        "occurrence": index + 1,
                        "page": found.page + 1,
                        "quote": term_text::sanitize(&found.quote, QUOTE_PREVIEW_CHARS * 2),
                        "context": term_text::sanitize(&found.context, QUOTE_PREVIEW_CHARS * 2),
                    })
                })
                .collect();
            let page = matches.first().map(|found| found.page + 1).unwrap_or(1);
            let message = format!(
                "{} matches on page {page}; pass --occurrence 1..{} to pick one",
                matches.len(),
                matches.len()
            );
            ambiguous_exit(json, message, payload)
        }
        other => error_exit(json, other.to_string()),
    }
}

#[derive(Debug)]
struct AddReport {
    doc: String,
    author: String,
    batch: Option<String>,
    skipped: usize,
    dry_run: bool,
    items: Vec<serde_json::Value>,
}

fn pending_item_json(
    author: &str,
    validated: &ValidatedSpec,
    geometry: &MarkGeometry,
) -> serde_json::Value {
    serde_json::json!({
        "id": serde_json::Value::Null,
        "ref": serde_json::Value::Null,
        "page": geometry.page + 1,
        "kind": kind_name(kind_for(validated)),
        "style": validated.style.as_str(),
        "author": author,
        "color": validated.color.name(),
        "batch": validated.batch,
        "rect": rect_array(&geometry.rect),
        "rects": geometry.rects.iter().map(rect_array).collect::<Vec<_>>(),
        "quote": geometry.quote,
        "note": validated.note,
        "created_ms": serde_json::Value::Null,
        "updated_ms": serde_json::Value::Null,
    })
}

fn open_pdf<'a>(
    engine: &'a doc::PdfEngine,
    target: &TargetDoc,
    password: Option<&str>,
    json: bool,
) -> Result<PdfDocument<'a>> {
    let pdf_path = target.pdf_path.clone().ok_or_else(|| {
        error_exit(
            json,
            format!(
                "no PDF file for '{}'; pass an explicit target",
                target.display_title
            ),
        )
    })?;
    if !pdf_path.is_file() {
        return Err(error_exit(
            json,
            format!("{} is not a readable file", pdf_path.display()),
        )
        .into());
    }
    Ok(engine
        .open(&pdf_path, password)
        .map_err(|err| error_exit(json, format!("{err:#}")))?)
}

fn add_marks(
    ctx: &Ctx,
    target: &TargetDoc,
    spec: &AddSpec,
    password: Option<&str>,
    dry_run: bool,
    json: bool,
) -> Result<AddReport> {
    let validated = validate_spec(spec, json)?;
    let engine = shared_engine().map_err(|err| error_exit(json, format!("{err:#}")))?;
    let geometries = {
        let pdf = open_pdf(engine, target, password, json)?;
        resolve_geometry(&pdf, &validated, json)?
    };
    let now = shelf::now_ms();

    if dry_run {
        let existing =
            annotations::load_layer(&ctx.annot_dir, &target.state_key, &validated.author).0;
        let skipped = geometries
            .iter()
            .filter(|geometry| {
                existing.contains_equivalent(geometry.page, validated.style, &geometry.rects)
            })
            .count();
        let items = geometries
            .iter()
            .map(|geometry| pending_item_json(&validated.author, &validated, geometry))
            .collect();
        return Ok(AddReport {
            doc: target.display_title.clone(),
            author: validated.author,
            batch: validated.batch,
            skipped,
            dry_run: true,
            items,
        });
    }

    let mut skipped = 0usize;
    let (ids, store) = annotations::transact_layer(
        &ctx.annot_dir,
        &target.state_key,
        &validated.author,
        |store| {
            let mut ids = Vec::new();
            for geometry in &geometries {
                if store.contains_equivalent(geometry.page, validated.style, &geometry.rects) {
                    skipped += 1;
                    continue;
                }
                ids.push(store.add_styled(
                    geometry.page,
                    kind_for(&validated),
                    validated.style,
                    validated.color,
                    geometry.rect,
                    geometry.rects.clone(),
                    &geometry.quote,
                    &validated.note,
                    &validated.author,
                    validated.batch.as_deref(),
                    now,
                ));
            }
            Ok(ids)
        },
    )
    .map_err(|err| error_exit(json, format!("could not write annotations: {err:#}")))?;

    let items = ids
        .iter()
        .filter_map(|id| {
            store
                .get(*id)
                .map(|annotation| item_json(&validated.author, annotation))
        })
        .collect();

    ctx.notify(&target.state_key, &validated.author);

    Ok(AddReport {
        doc: target.display_title.clone(),
        author: validated.author,
        batch: validated.batch,
        skipped,
        dry_run: false,
        items,
    })
}

struct AddOptions {
    target: Option<String>,
    active: bool,
    by: String,
    style: String,
    color: String,
    note: Option<String>,
    batch: Option<String>,
    page: i32,
    match_phrase: Option<String>,
    from: Option<String>,
    to: Option<String>,
    occurrence: Option<usize>,
    all: bool,
    rect: Option<String>,
    password: Option<String>,
    dry_run: bool,
    json: bool,
}

fn print_add_report(report: &AddReport, json: bool) -> Result<()> {
    if json {
        let payload = serde_json::json!({
            "ok": true,
            "doc": report.doc,
            "layer": report.author,
            "batch": report.batch,
            "dry_run": report.dry_run,
            "added": report.items,
            "skipped_duplicates": report.skipped,
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    let verb = if report.dry_run { "would add" } else { "added" };
    println!(
        "{verb} {} marks to {} (layer {}, {} duplicates skipped)",
        report.items.len(),
        term_text::sanitize(&report.doc, TITLE_CHARS),
        report.author,
        report.skipped
    );
    for item in &report.items {
        let page = item.get("page").and_then(|v| v.as_i64()).unwrap_or(1);
        let kind = item
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or("highlight");
        let style = item
            .get("style")
            .and_then(|v| v.as_str())
            .unwrap_or("highlight");
        let color = item
            .get("color")
            .and_then(|v| v.as_str())
            .unwrap_or("amber");
        let quote = item.get("quote").and_then(|v| v.as_str()).unwrap_or("");
        let id = match item.get("id").and_then(|v| v.as_u64()) {
            Some(id) => format!("{}:{id}", report.author),
            None => format!("{}:new", report.author),
        };
        let tag = if kind == "note" {
            "NOTE".to_string()
        } else {
            style.to_ascii_uppercase()
        };
        print!("{id}  p{page}  {tag}  {color}");
        if !quote.is_empty() {
            print!("  \"{}\"", term_text::sanitize(quote, QUOTE_PREVIEW_CHARS));
        }
        println!();
    }
    Ok(())
}

fn run_add(opts: AddOptions) -> Result<()> {
    let ctx = Ctx::from_env()?;
    let targets = resolve_targets(
        ResolveSpec {
            target: opts.target.as_deref(),
            active: opts.active,
            stack: false,
        },
        ctx.run_dir.as_deref(),
        &cwd(),
        opts.json,
    )?;
    let target = targets
        .into_iter()
        .next()
        .ok_or_else(|| error_exit(opts.json, "no document to annotate"))?;
    let spec = AddSpec {
        by: opts.by,
        style: opts.style,
        color: opts.color,
        note: opts.note.unwrap_or_default(),
        batch: opts.batch,
        page: opts.page,
        match_phrase: opts.match_phrase,
        from: opts.from,
        to: opts.to,
        occurrence: opts.occurrence,
        all: opts.all,
        rect: opts.rect,
    };
    let password = password_or_env(opts.password.as_deref());
    let report = add_marks(
        &ctx,
        &target,
        &spec,
        password.as_deref(),
        opts.dry_run,
        opts.json,
    )?;
    print_add_report(&report, opts.json)
}

struct ApplyOptions {
    target: Option<String>,
    input: Option<String>,
    active: bool,
    by: String,
    batch: Option<String>,
    password: Option<String>,
    dry_run: bool,
    json: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchItem {
    #[serde(default)]
    op: Option<String>,
    #[serde(default)]
    page: Option<i32>,
    #[serde(default, rename = "match")]
    match_phrase: Option<String>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
    #[serde(default)]
    rect: Option<serde_json::Value>,
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    style: Option<String>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    batch: Option<String>,
    #[serde(default)]
    occurrence: Option<usize>,
    #[serde(default)]
    all: Option<bool>,
    #[serde(default)]
    kind: Option<String>,
}

fn read_batch_input(path: &str) -> Result<String> {
    if path == "-" {
        let mut raw = String::new();
        std::io::stdin()
            .read_to_string(&mut raw)
            .context("could not read the batch from stdin")?;
        return Ok(raw);
    }
    fs::read_to_string(path).with_context(|| format!("could not read batch file {path}"))
}

fn batch_rect_arg(value: &serde_json::Value, index: usize, json: bool) -> Result<String> {
    if let Some(text) = value.as_str() {
        return Ok(text.to_string());
    }
    let Some(array) = value.as_array() else {
        return Err(error_exit(
            json,
            format!("item {index}: rect must be [x0,y0,x1,y1] or a comma separated string"),
        )
        .into());
    };
    if array.len() != 4 {
        return Err(error_exit(json, format!("item {index}: rect needs 4 numbers")).into());
    }
    let mut parts = Vec::with_capacity(4);
    for slot in array {
        let Some(number) = slot.as_f64() else {
            return Err(
                error_exit(json, format!("item {index}: rect values must be numbers")).into(),
            );
        };
        parts.push(format!("{number}"));
    }
    Ok(parts.join(","))
}

fn item_exit(json: bool, index: usize, message: impl Into<String>) -> anyhow::Error {
    CliExit::new(json, EXIT_ERROR, "error", message)
        .with("index", serde_json::json!(index))
        .into()
}

fn parse_batch(raw: &str, batch_id: Option<String>, json: bool) -> Result<Vec<(usize, AddSpec)>> {
    let root: serde_json::Value = serde_json::from_str(raw).context("batch is not valid JSON")?;
    let items = match &root {
        serde_json::Value::Array(items) => items.clone(),
        serde_json::Value::Object(map) => map
            .get("items")
            .and_then(|value| value.as_array())
            .cloned()
            .ok_or_else(|| error_exit(json, "batch object needs an items array"))?,
        _ => {
            return Err(
                error_exit(json, "batch must be a JSON array or an object with items").into(),
            );
        }
    };
    if items.is_empty() {
        return Err(error_exit(json, "batch has no items").into());
    }

    let mut specs = Vec::with_capacity(items.len());
    for (index, value) in items.into_iter().enumerate() {
        let item: BatchItem = serde_json::from_value(value)
            .map_err(|err| item_exit(json, index, format!("item {index}: {err}")))?;
        let op = item
            .op
            .as_deref()
            .unwrap_or("add")
            .trim()
            .to_ascii_lowercase();
        let mut style = item.style.unwrap_or_else(|| "highlight".to_string());
        let note = item.note.unwrap_or_default().trim().to_string();
        match op.as_str() {
            "add" | "note" => {}
            "highlight" => style = "highlight".to_string(),
            "underline" => style = "underline".to_string(),
            other => {
                return Err(item_exit(
                    json,
                    index,
                    format!("item {index}: unknown op '{other}'"),
                ));
            }
        }
        if op == "note" && note.is_empty() {
            return Err(item_exit(
                json,
                index,
                format!("item {index}: a note op needs a note body"),
            ));
        }
        if let Some(kind) = item.kind.as_deref() {
            match kind.trim().to_ascii_lowercase().as_str() {
                "note" => {
                    if note.is_empty() {
                        return Err(item_exit(
                            json,
                            index,
                            format!("item {index}: kind note needs a note body"),
                        ));
                    }
                }
                "highlight" | "underline" => {}
                other => {
                    return Err(item_exit(
                        json,
                        index,
                        format!("item {index}: unknown kind '{other}'"),
                    ));
                }
            }
        }
        let rect = match item.rect {
            Some(value) => Some(batch_rect_arg(&value, index, json)?),
            None => None,
        };
        specs.push((
            index,
            AddSpec {
                by: String::new(),
                style,
                color: item.color.unwrap_or_else(|| "amber".to_string()),
                note,
                batch: batch_id.clone().or(item.batch),
                page: item.page.unwrap_or(1),
                match_phrase: item.match_phrase,
                from: item.from,
                to: item.to,
                occurrence: item.occurrence,
                all: item.all.unwrap_or(false),
                rect,
            },
        ));
    }
    Ok(specs)
}

#[derive(Debug)]
struct ApplyReport {
    doc: String,
    author: String,
    batch: Option<String>,
    skipped: usize,
    dry_run: bool,
    items: Vec<serde_json::Value>,
}

fn attach_index(err: anyhow::Error, index: usize) -> anyhow::Error {
    match err.downcast::<CliExit>() {
        Ok(exit) => exit.with("index", serde_json::json!(index)).into(),
        Err(err) => err,
    }
}

fn apply_batch(
    ctx: &Ctx,
    target: &TargetDoc,
    raw: &str,
    by: &str,
    batch: Option<String>,
    password: Option<&str>,
    dry_run: bool,
    json: bool,
) -> Result<ApplyReport> {
    let author = annotations::validate_agent_author(by)
        .map_err(|err| error_exit(json, format!("{err:#}")))?;
    let batch = batch
        .map(|value| term_text::sanitize(&value, MAX_BATCH_CHARS))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| format!("batch-{}-{}", std::process::id(), shelf::now_ms()));

    let mut parsed = parse_batch(raw, Some(batch.clone()), json)?;
    for (_, spec) in parsed.iter_mut() {
        spec.by = author.clone();
    }

    let engine = shared_engine().map_err(|err| error_exit(json, format!("{err:#}")))?;
    let mut resolved: Vec<(ValidatedSpec, Vec<MarkGeometry>)> = Vec::new();
    {
        let pdf = open_pdf(engine, target, password, json)?;
        for (index, spec) in &parsed {
            let validated =
                validate_spec(spec, json).map_err(|err| attach_index(err.into(), *index))?;
            let geometries = resolve_geometry(&pdf, &validated, json)
                .map_err(|err| attach_index(err.into(), *index))?;
            resolved.push((validated, geometries));
        }
    }

    if dry_run {
        let existing = annotations::load_layer(&ctx.annot_dir, &target.state_key, &author).0;
        let mut skipped = 0usize;
        let mut items = Vec::new();
        for (validated, geometries) in &resolved {
            for geometry in geometries {
                if existing.contains_equivalent(geometry.page, validated.style, &geometry.rects) {
                    skipped += 1;
                    continue;
                }
                items.push(pending_item_json(&author, validated, geometry));
            }
        }
        return Ok(ApplyReport {
            doc: target.display_title.clone(),
            author,
            batch: Some(batch),
            skipped,
            dry_run: true,
            items,
        });
    }

    let now = shelf::now_ms();
    let mut skipped = 0usize;
    let (ids, store) =
        annotations::transact_layer(&ctx.annot_dir, &target.state_key, &author, |store| {
            let mut ids = Vec::new();
            for (validated, geometries) in &resolved {
                for geometry in geometries {
                    if store.contains_equivalent(geometry.page, validated.style, &geometry.rects) {
                        skipped += 1;
                        continue;
                    }
                    ids.push(store.add_styled(
                        geometry.page,
                        kind_for(validated),
                        validated.style,
                        validated.color,
                        geometry.rect,
                        geometry.rects.clone(),
                        &geometry.quote,
                        &validated.note,
                        &author,
                        validated.batch.as_deref(),
                        now,
                    ));
                }
            }
            Ok(ids)
        })
        .map_err(|err| error_exit(json, format!("could not write annotations: {err:#}")))?;

    let items = ids
        .iter()
        .filter_map(|id| {
            store
                .get(*id)
                .map(|annotation| item_json(&author, annotation))
        })
        .collect();

    ctx.notify(&target.state_key, &author);

    Ok(ApplyReport {
        doc: target.display_title.clone(),
        author,
        batch: Some(batch),
        skipped,
        dry_run: false,
        items,
    })
}

fn run_apply(opts: ApplyOptions) -> Result<()> {
    let (target_arg, input) = match (opts.target, opts.input) {
        (Some(target), Some(input)) => (Some(target), input),
        (Some(only), None) => (None, only),
        (None, Some(input)) => (None, input),
        (None, None) => {
            return Err(error_exit(opts.json, "missing batch file; pass a path or -").into());
        }
    };
    let ctx = Ctx::from_env()?;
    let targets = resolve_targets(
        ResolveSpec {
            target: target_arg.as_deref(),
            active: opts.active,
            stack: false,
        },
        ctx.run_dir.as_deref(),
        &cwd(),
        opts.json,
    )?;
    let target = targets
        .into_iter()
        .next()
        .ok_or_else(|| error_exit(opts.json, "no document to annotate"))?;
    let raw = read_batch_input(&input)?;
    let password = password_or_env(opts.password.as_deref());
    let report = apply_batch(
        &ctx,
        &target,
        &raw,
        &opts.by,
        opts.batch,
        password.as_deref(),
        opts.dry_run,
        opts.json,
    )?;

    if opts.json {
        let payload = serde_json::json!({
            "ok": true,
            "doc": report.doc,
            "layer": report.author,
            "batch": report.batch,
            "dry_run": report.dry_run,
            "added": report.items,
            "skipped_duplicates": report.skipped,
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        let verb = if report.dry_run { "would add" } else { "added" };
        println!(
            "{verb} {} marks to {} (layer {}, batch {}, {} duplicates skipped)",
            report.items.len(),
            term_text::sanitize(&report.doc, TITLE_CHARS),
            report.author,
            report.batch.as_deref().unwrap_or("-"),
            report.skipped
        );
    }
    Ok(())
}

fn split_target_values(
    values: &[String],
    active: bool,
    json: bool,
) -> Result<(Option<&str>, Vec<&str>), CliExit> {
    let Some(first) = values.first() else {
        return Err(error_exit(json, "missing arguments"));
    };
    if !active && first.parse::<u64>().is_err() {
        let rest = values[1..].iter().map(String::as_str).collect();
        return Ok((Some(first.as_str()), rest));
    }
    Ok((None, values.iter().map(String::as_str).collect()))
}

fn parse_ids(ids: &[&str], json: bool) -> Result<Vec<u64>, CliExit> {
    if ids.is_empty() {
        return Err(error_exit(json, "missing mark ids"));
    }
    let mut parsed = Vec::with_capacity(ids.len());
    for raw in ids {
        let id = raw
            .parse::<u64>()
            .map_err(|_| error_exit(json, format!("'{raw}' is not a numeric mark id")))?;
        parsed.push(id);
    }
    Ok(parsed)
}

fn run_rm(values: &[String], active: bool, by: &str, json: bool) -> Result<()> {
    let (target_arg, raw_ids) = split_target_values(values, active, json)?;
    let ids = parse_ids(&raw_ids, json)?;
    let author = annotations::validate_agent_author(by)
        .map_err(|err| error_exit(json, format!("{err:#}")))?;
    let ctx = Ctx::from_env()?;
    let targets = resolve_targets(
        ResolveSpec {
            target: target_arg,
            active,
            stack: false,
        },
        ctx.run_dir.as_deref(),
        &cwd(),
        json,
    )?;
    let target = targets
        .into_iter()
        .next()
        .ok_or_else(|| error_exit(json, "no document to annotate"))?;

    let (removed, _store) =
        annotations::transact_layer(&ctx.annot_dir, &target.state_key, &author, |store| {
            let mut removed = Vec::new();
            for id in &ids {
                if store.remove(*id).is_some() {
                    removed.push(*id);
                }
            }
            Ok(removed)
        })
        .map_err(|err| error_exit(json, format!("could not write annotations: {err:#}")))?;

    if removed.is_empty() {
        return Err(no_match_exit(
            json,
            format!("no marks with those ids in layer {author}"),
            Vec::new(),
        )
        .into());
    }
    ctx.notify(&target.state_key, &author);

    if json {
        let payload = serde_json::json!({
            "ok": true,
            "doc": target.display_title,
            "layer": author,
            "removed": removed,
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        println!(
            "removed {} marks from {} layer {author}",
            removed.len(),
            term_text::sanitize(&target.display_title, TITLE_CHARS)
        );
    }
    Ok(())
}

fn run_note(values: &[String], active: bool, by: &str, json: bool) -> Result<()> {
    let (target_arg, rest) = split_target_values(values, active, json)?;
    if rest.len() < 2 {
        return Err(error_exit(json, "expected <ID> <TEXT>").into());
    }
    let id = rest[0]
        .parse::<u64>()
        .map_err(|_| error_exit(json, format!("'{}' is not a numeric mark id", rest[0])))?;
    let text = rest[1..].join(" ");
    if text.trim().is_empty() {
        return Err(error_exit(json, "note text is empty").into());
    }
    let author = annotations::validate_agent_author(by)
        .map_err(|err| error_exit(json, format!("{err:#}")))?;
    let ctx = Ctx::from_env()?;
    let targets = resolve_targets(
        ResolveSpec {
            target: target_arg,
            active,
            stack: false,
        },
        ctx.run_dir.as_deref(),
        &cwd(),
        json,
    )?;
    let target = targets
        .into_iter()
        .next()
        .ok_or_else(|| error_exit(json, "no document to annotate"))?;

    let now = shelf::now_ms();
    let (updated, store) =
        annotations::transact_layer(&ctx.annot_dir, &target.state_key, &author, |store| {
            Ok(store.update_note(id, &text, now))
        })
        .map_err(|err| error_exit(json, format!("could not write annotations: {err:#}")))?;

    if !updated {
        return Err(no_match_exit(
            json,
            format!("no mark with id {id} in layer {author}"),
            Vec::new(),
        )
        .into());
    }
    ctx.notify(&target.state_key, &author);

    let item = store
        .get(id)
        .map(|annotation| item_json(&author, annotation));
    if json {
        let payload = serde_json::json!({
            "ok": true,
            "doc": target.display_title,
            "layer": author,
            "item": item,
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        println!(
            "updated note on {author}:{id} in {}",
            term_text::sanitize(&target.display_title, TITLE_CHARS)
        );
    }
    Ok(())
}

fn clear_layer(
    ctx: &Ctx,
    target: &TargetDoc,
    by: &str,
    batch: Option<&str>,
    json: bool,
) -> Result<(Vec<String>, usize)> {
    let lowered = by.trim().to_ascii_lowercase();
    let layers: Vec<String> = if lowered == "agent" || lowered == "agents" {
        annotations::list_agent_layers(&ctx.annot_dir, &target.state_key)
    } else {
        vec![
            annotations::validate_agent_author(by)
                .map_err(|err| error_exit(json, format!("{err:#}")))?,
        ]
    };

    let mut removed = 0usize;
    let mut cleared = Vec::new();
    for layer in &layers {
        let count = annotations::clear_agent_layer(&ctx.annot_dir, &target.state_key, layer, batch)
            .map_err(|err| error_exit(json, format!("could not clear layer {layer}: {err:#}")))?;
        if count > 0 {
            cleared.push(layer.clone());
        }
        removed += count;
    }
    if removed > 0
        && let Some(first) = layers.first()
    {
        ctx.notify(&target.state_key, first);
    }
    Ok((cleared, removed))
}

fn run_clear(
    target_arg: Option<&str>,
    active: bool,
    by: &str,
    batch: Option<&str>,
    json: bool,
) -> Result<()> {
    let ctx = Ctx::from_env()?;
    let targets = resolve_targets(
        ResolveSpec {
            target: target_arg,
            active,
            stack: false,
        },
        ctx.run_dir.as_deref(),
        &cwd(),
        json,
    )?;
    let target = targets
        .into_iter()
        .next()
        .ok_or_else(|| error_exit(json, "no document to annotate"))?;
    let (cleared, removed) = clear_layer(&ctx, &target, by, batch, json)?;

    if json {
        let payload = serde_json::json!({
            "ok": true,
            "doc": target.display_title,
            "layers": cleared,
            "batch": batch,
            "removed": removed,
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        println!(
            "removed {removed} marks from {}",
            term_text::sanitize(&target.display_title, TITLE_CHARS)
        );
    }
    Ok(())
}

struct ExportRequest {
    target: Option<String>,
    active: bool,
    obsidian: bool,
    output: Option<PathBuf>,
    include_agent: bool,
    force: bool,
    json: bool,
}

fn run_export(req: ExportRequest) -> Result<()> {
    let ctx = Ctx::from_env()?;
    let targets = resolve_targets(
        ResolveSpec {
            target: req.target.as_deref(),
            active: req.active,
            stack: false,
        },
        ctx.run_dir.as_deref(),
        &cwd(),
        req.json,
    )?;
    let target = targets
        .into_iter()
        .next()
        .ok_or_else(|| error_exit(req.json, "no document to export"))?;
    let (markdown, count) = export_markdown(&ctx, &target, req.obsidian, req.include_agent);

    if let Some(path) = req.output.as_deref() {
        let written = write_export(&markdown, path, req.force, req.json)?;
        if req.json {
            let payload = serde_json::json!({
                "ok": true,
                "path": written.to_string_lossy(),
                "state_key": target.state_key,
                "annotations": count,
                "bytes": markdown.len(),
            });
            println!("{}", serde_json::to_string_pretty(&payload)?);
        } else {
            println!(
                "exported {count} annotations to {}",
                term_text::sanitize(&written.to_string_lossy(), 400)
            );
        }
        return Ok(());
    }

    if req.json {
        let payload = serde_json::json!({
            "state_key": target.state_key,
            "title": target.display_title,
            "annotations": count,
            "markdown": markdown,
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }

    let mut out = std::io::stdout();
    if out.is_terminal() {
        write!(out, "{}", term_text::sanitize_multiline(&markdown))?;
    } else {
        write!(out, "{markdown}")?;
    }
    out.flush()?;
    Ok(())
}

fn export_markdown(
    ctx: &Ctx,
    target: &TargetDoc,
    obsidian: bool,
    include_agent: bool,
) -> (String, usize) {
    let (human, agents, warnings) = annotations::load_all_layers(&ctx.annot_dir, &target.state_key);
    for warning in warnings {
        eprintln!("warning: {}", term_text::sanitize(&warning, 200));
    }
    let agent_items: usize = agents.iter().map(|(_, store)| store.items.len()).sum();
    let count = human.items.len() + if include_agent { agent_items } else { 0 };
    let created_ymd = annotations::utc_ymd(shelf::now_ms());
    let title = if !target.display_title.trim().is_empty() {
        target.display_title.clone()
    } else if !human.title.trim().is_empty() {
        human.title.clone()
    } else {
        target.state_key.clone()
    };
    let markdown = annotations::to_obsidian_markdown(
        &annotations::ExportMeta {
            title: &title,
            state_key: &target.state_key,
            created_ymd: &created_ymd,
        },
        &human,
        &agents,
        &annotations::ExportOptions {
            obsidian,
            include_agent,
        },
    );
    (markdown, count)
}

fn write_export(markdown: &str, path: &Path, force: bool, json: bool) -> Result<PathBuf> {
    let written = crate::paths::write_private_file(path, markdown.as_bytes(), force)
        .map_err(|err| error_exit(json, format!("{err:#}")))?;
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hoja-annot-cli-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn fixture() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/1706.03762.pdf")
    }

    fn fixture_ready() -> bool {
        fixture().is_file() && shared_engine().is_ok()
    }

    fn spec_with_match(phrase: &str) -> AddSpec {
        AddSpec {
            by: "fx".to_string(),
            style: "highlight".to_string(),
            color: "amber".to_string(),
            note: String::new(),
            batch: Some("test-batch".to_string()),
            page: 1,
            match_phrase: Some(phrase.to_string()),
            from: None,
            to: None,
            occurrence: None,
            all: false,
            rect: None,
        }
    }

    fn target_for(state_key: &str) -> TargetDoc {
        TargetDoc {
            state_key: state_key.to_string(),
            display_title: "Attention Is All You Need".to_string(),
            pdf_path: Some(fixture()),
        }
    }

    fn ctx_for(dir: &Path) -> Ctx {
        Ctx {
            annot_dir: dir.join("annotations"),
            run_dir: None,
        }
    }

    #[test]
    fn cli_rejects_by_human_and_invalid_color_or_style() {
        let mut spec = spec_with_match("Attention Is All You Need");
        spec.by = "human".to_string();
        let err = validate_spec(&spec, true).expect_err("human author rejected");
        assert_eq!(err.code, EXIT_ERROR);
        assert!(err.message().contains("human"), "{}", err.message());

        let mut spec = spec_with_match("Attention Is All You Need");
        spec.color = "purple".to_string();
        let err = validate_spec(&spec, true).expect_err("invalid color rejected");
        assert_eq!(err.code, EXIT_ERROR);
        assert!(err.message().contains("color"), "{}", err.message());

        let mut spec = spec_with_match("Attention Is All You Need");
        spec.style = "wave".to_string();
        let err = validate_spec(&spec, true).expect_err("invalid style rejected");
        assert_eq!(err.code, EXIT_ERROR);
        assert!(err.message().contains("style"), "{}", err.message());

        let mut spec = spec_with_match("Attention Is All You Need");
        spec.by = "Agent One".to_string();
        let err = validate_spec(&spec, true).expect_err("invalid agent slug rejected");
        assert_eq!(err.code, EXIT_ERROR);

        let mut spec = spec_with_match("Attention Is All You Need");
        spec.match_phrase = None;
        let err = validate_spec(&spec, true).expect_err("missing geometry rejected");
        assert_eq!(err.code, EXIT_ERROR);

        let valid = validate_spec(&spec_with_match("attention"), true).expect("valid spec");
        assert_eq!(valid.author, "fx");
        assert_eq!(valid.style, AnnotStyle::Highlight);
        assert_eq!(valid.color, HighlightColor::Amber);
        assert_eq!(kind_for(&valid), AnnotKind::Highlight);

        let mut noted = spec_with_match("attention");
        noted.note = "core idea".to_string();
        let valid = validate_spec(&noted, true).expect("noted spec");
        assert_eq!(kind_for(&valid), AnnotKind::Note);
        assert_eq!(valid.style, AnnotStyle::Highlight);
    }

    #[test]
    fn cli_add_match_returns_exit_3_on_no_match_and_exit_4_on_ambiguous() {
        if !fixture_ready() {
            eprintln!("skipping: fixture or pdfium bindings unavailable");
            return;
        }
        let dir = temp_dir("match-errors");
        let ctx = ctx_for(&dir);

        let missing = spec_with_match("this phrase is definitely not on the page");
        let err = add_marks(
            &ctx,
            &target_for("match-missing"),
            &missing,
            None,
            true,
            true,
        )
        .expect_err("no match");
        let exit = err.downcast_ref::<CliExit>().expect("cli exit");
        assert_eq!(exit.code, EXIT_NO_MATCH, "{}", exit.message());
        assert_eq!(
            exit.body.get("error").and_then(|value| value.as_str()),
            Some("no_match")
        );
        assert!(exit.body.get("candidates").is_some());
        assert!(
            !annotations::layer_store_path(&ctx.annot_dir, "match-missing", "fx")
                .expect("layer path")
                .exists(),
            "a failed match must not write a layer"
        );

        let engine = shared_engine().expect("engine");
        let pdf = engine.open(&fixture(), None).expect("open fixture");
        let mut ambiguous_page = None;
        for page in 1..=4 {
            let mut spec = spec_with_match("the");
            spec.page = page;
            let validated = validate_spec(&spec, true).expect("valid");
            match resolve_geometry(&pdf, &validated, true) {
                Ok(_) => continue,
                Err(err) if err.code == EXIT_AMBIGUOUS => {
                    assert_eq!(
                        err.body.get("error").and_then(|value| value.as_str()),
                        Some("ambiguous")
                    );
                    let matches = err
                        .body
                        .get("matches")
                        .and_then(|value| value.as_array())
                        .expect("matches array");
                    assert!(!matches.is_empty());
                    assert_eq!(
                        matches[0].get("occurrence").and_then(|v| v.as_u64()),
                        Some(1)
                    );
                    assert!(matches[0].get("context").is_some());
                    assert!(err.message().contains("--occurrence"));
                    ambiguous_page = Some(page);
                    break;
                }
                Err(_) => continue,
            }
        }
        assert!(
            ambiguous_page.is_some(),
            "expected an ambiguous page for 'the'"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cli_batch_apply_is_all_or_nothing_and_dedupes() {
        if !fixture_ready() {
            eprintln!("skipping: fixture or pdfium bindings unavailable");
            return;
        }
        let dir = temp_dir("batch");
        let ctx = ctx_for(&dir);
        let target = target_for("batch-doc");

        let dirty = r#"[
            {"op": "add", "page": 1, "match": "The dominant sequence transduction models", "color": "mint"},
            {"op": "add", "page": 1, "match": "not on this page at all zzz", "color": "rose"}
        ]"#;
        let err = apply_batch(
            &ctx,
            &target,
            dirty,
            "fx",
            Some("batch-a".to_string()),
            None,
            false,
            true,
        )
        .expect_err("batch fails");
        let exit = err.downcast_ref::<CliExit>().expect("cli exit");
        assert_eq!(exit.code, EXIT_NO_MATCH, "{}", exit.message());
        assert_eq!(
            exit.body.get("index").and_then(|value| value.as_u64()),
            Some(1)
        );
        let layer_path =
            annotations::layer_store_path(&ctx.annot_dir, &target.state_key, "fx").expect("path");
        assert!(!layer_path.exists(), "failed batch must write nothing");

        let clean = r#"[
            {"op": "add", "page": 1, "match": "Attention Is All You Need", "color": "mint"},
            {"op": "add", "page": 1, "from": "The dominant sequence transduction models", "to": "an encoder and a decoder", "color": "rose", "style": "underline"}
        ]"#;
        let report = apply_batch(
            &ctx,
            &target,
            clean,
            "fx",
            Some("batch-b".to_string()),
            None,
            false,
            true,
        )
        .expect("clean batch");
        assert_eq!(report.items.len(), 2);
        assert_eq!(report.skipped, 0);
        let store = annotations::load_layer(&ctx.annot_dir, &target.state_key, "fx").0;
        assert_eq!(store.items.len(), 2);
        assert!(
            store
                .items
                .iter()
                .all(|item| item.batch.as_deref() == Some("batch-b"))
        );
        assert!(
            store
                .items
                .iter()
                .any(|item| item.kind == AnnotKind::Highlight && !item.quote.is_empty())
        );
        assert!(
            store
                .items
                .iter()
                .any(|item| item.style == AnnotStyle::Underline && item.rects.len() > 1)
        );

        let again = apply_batch(
            &ctx,
            &target,
            clean,
            "fx",
            Some("batch-c".to_string()),
            None,
            false,
            true,
        )
        .expect("re-apply");
        assert_eq!(again.items.len(), 0);
        assert_eq!(again.skipped, 2);
        let store = annotations::load_layer(&ctx.annot_dir, &target.state_key, "fx").0;
        assert_eq!(store.items.len(), 2);

        let dry = apply_batch(
            &ctx,
            &target,
            clean,
            "fx",
            Some("batch-d".to_string()),
            None,
            true,
            true,
        )
        .expect("dry run");
        assert!(dry.dry_run);
        assert_eq!(dry.skipped, 2);
        assert!(dry.items.is_empty());
        assert_eq!(
            annotations::load_layer(&ctx.annot_dir, &target.state_key, "fx")
                .0
                .items
                .len(),
            2
        );

        let bad_color = r#"[{"op": "add", "page": 1, "match": "Attention", "color": "purple"}]"#;
        let err = apply_batch(
            &ctx,
            &target,
            bad_color,
            "fx",
            Some("batch-e".to_string()),
            None,
            false,
            true,
        )
        .expect_err("invalid color fails the batch");
        let exit = err.downcast_ref::<CliExit>().expect("cli exit");
        assert_eq!(exit.code, EXIT_ERROR);
        assert_eq!(
            exit.body.get("index").and_then(|value| value.as_u64()),
            Some(0)
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cli_clear_by_agent_never_touches_human_annotations() {
        let dir = temp_dir("clear");
        let ctx = ctx_for(&dir);
        let target = TargetDoc {
            state_key: "clear-doc".to_string(),
            display_title: "Clear Doc".to_string(),
            pdf_path: None,
        };
        let rect = NormRect::new_clamped(0.1, 0.1, 0.5, 0.2).expect("rect");

        annotations::transact_layer(&ctx.annot_dir, &target.state_key, HUMAN_LAYER, |store| {
            store.add_styled(
                0,
                AnnotKind::Highlight,
                AnnotStyle::Highlight,
                HighlightColor::Amber,
                rect,
                vec![],
                "human quote",
                "",
                HUMAN_LAYER,
                None,
                1,
            );
            Ok(())
        })
        .expect("human layer");

        for agent in ["fx", "other"] {
            annotations::transact_layer(&ctx.annot_dir, &target.state_key, agent, |store| {
                store.add_styled(
                    0,
                    AnnotKind::Highlight,
                    AnnotStyle::Underline,
                    HighlightColor::Sky,
                    rect,
                    vec![],
                    "agent quote",
                    "",
                    agent,
                    Some("batch-x"),
                    2,
                );
                Ok(())
            })
            .expect("agent layer");
        }

        let (cleared, removed) = clear_layer(&ctx, &target, "agent", None, true).expect("clear");
        assert_eq!(removed, 2);
        assert_eq!(cleared.len(), 2);
        let human = annotations::load(&ctx.annot_dir, &target.state_key).0;
        assert_eq!(human.items.len(), 1);
        assert_eq!(human.items[0].author, HUMAN_LAYER);
        assert!(annotations::list_agent_layers(&ctx.annot_dir, &target.state_key).is_empty());

        let err = clear_layer(&ctx, &target, "human", None, true).expect_err("human rejected");
        let exit = err.downcast_ref::<CliExit>().expect("cli exit");
        assert_eq!(exit.code, EXIT_ERROR);
        assert!(exit.message().contains("human"), "{}", exit.message());
        let human = annotations::load(&ctx.annot_dir, &target.state_key).0;
        assert_eq!(human.items.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cli_add_note_keeps_underline_style() {
        if !fixture_ready() {
            eprintln!("skipping: fixture or pdfium bindings unavailable");
            return;
        }
        let dir = temp_dir("note-style");
        let ctx = ctx_for(&dir);
        let target = target_for("note-style-doc");

        let mut spec = spec_with_match("Attention Is All You Need");
        spec.style = "underline".to_string();
        spec.color = "rose".to_string();
        spec.note = "caveat".to_string();
        spec.page = 1;

        let report = add_marks(&ctx, &target, &spec, None, false, true).expect("add note");
        assert_eq!(report.items.len(), 1);

        let store = annotations::load_layer(&ctx.annot_dir, &target.state_key, "fx").0;
        assert_eq!(store.items.len(), 1);
        let item = &store.items[0];
        assert_eq!(item.kind, AnnotKind::Note);
        assert_eq!(item.style, AnnotStyle::Underline);
        assert_eq!(item.color, "rose");
        assert_eq!(item.note, "caveat");
        assert!(!item.quote.is_empty());

        let again = add_marks(&ctx, &target, &spec, None, false, true).expect("dedupe note");
        assert_eq!(again.items.len(), 0);
        assert_eq!(again.skipped, 1);
        assert_eq!(
            annotations::load_layer(&ctx.annot_dir, &target.state_key, "fx")
                .0
                .items
                .len(),
            1
        );

        let _ = fs::remove_dir_all(&dir);
    }

    fn seed_export_layers(ctx: &Ctx, state_key: &str) {
        let rect = NormRect::new_clamped(0.1, 0.1, 0.5, 0.2).expect("rect");
        annotations::transact_layer(&ctx.annot_dir, state_key, HUMAN_LAYER, |store| {
            store.add_styled(
                0,
                AnnotKind::Highlight,
                AnnotStyle::Highlight,
                HighlightColor::Amber,
                rect,
                vec![],
                "human quote",
                "",
                HUMAN_LAYER,
                None,
                1,
            );
            Ok(())
        })
        .expect("human layer");
        annotations::transact_layer(&ctx.annot_dir, state_key, "fx", |store| {
            store.add_styled(
                0,
                AnnotKind::Note,
                AnnotStyle::Highlight,
                HighlightColor::Sky,
                rect,
                vec![],
                "agent quote",
                "agent note",
                "fx",
                Some("batch-x"),
                2,
            );
            Ok(())
        })
        .expect("agent layer");
    }

    #[test]
    fn cli_export_includes_agent_layers_only_on_request() {
        let dir = temp_dir("export-layers");
        let ctx = ctx_for(&dir);
        let target = TargetDoc {
            state_key: "export-layers".to_string(),
            display_title: "Export Layers".to_string(),
            pdf_path: None,
        };
        seed_export_layers(&ctx, &target.state_key);

        let (human_only, count) = export_markdown(&ctx, &target, true, false);
        assert_eq!(count, 1);
        assert!(human_only.contains("human quote"), "{human_only}");
        assert!(!human_only.contains("agent note"), "{human_only}");
        assert!(human_only.starts_with("---\ntype: literature-note\n"));

        let (with_agent, count) = export_markdown(&ctx, &target, false, true);
        assert_eq!(count, 2);
        assert!(with_agent.contains("agent note"), "{with_agent}");
        assert!(!with_agent.contains("type: literature-note"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn cli_export_writes_private_file_and_refuses_unsafe_targets() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("export-file");
        let out = dir.join("note.md");
        write_export("# note\n", &out, false, true).expect("write export");
        let mode = fs::metadata(&out)
            .expect("export meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(fs::read_to_string(&out).expect("read export"), "# note\n");

        let err = write_export("# other\n", &out, false, true).expect_err("no overwrite");
        assert!(format!("{err:#}").contains("--force"), "{err:#}");
        assert_eq!(fs::read_to_string(&out).expect("read export"), "# note\n");

        write_export("# other\n", &out, true, true).expect("forced overwrite");
        assert_eq!(fs::read_to_string(&out).expect("read export"), "# other\n");

        let decoy = dir.join("decoy.md");
        fs::write(&decoy, b"decoy").expect("decoy");
        let link = dir.join("link.md");
        std::os::unix::fs::symlink(&decoy, &link).expect("symlink");
        let err = write_export("# linked\n", &link, true, true).expect_err("no symlink write");
        assert!(format!("{err:#}").contains("symlink"), "{err:#}");
        assert_eq!(fs::read(&decoy).expect("decoy read"), b"decoy");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cli_recent_lists_newest_annotations_and_resolves_workspace_paths() {
        let root = temp_dir("recent-annots");
        let annot_dir = root.join("annotations");
        fs::create_dir_all(&annot_dir).expect("mkdir annot");

        let fake_pdf = "/Users/example/books/speckled-band.pdf";
        let ws_json = serde_json::json!({
            "version": 1,
            "workspaces": [
                { "id": "ws1", "name": "Ingles", "icon": "books.vertical", "documentIDs": ["pdf:/Users/example/books/speckled-band.pdf"], "isCollapsed": false }
            ],
            "documents": {
                "pdf:/Users/example/books/speckled-band.pdf": {
                    "id": "pdf:/Users/example/books/speckled-band.pdf",
                    "title": "The Speckled Band",
                    "pdfPath": fake_pdf
                }
            }
        });
        fs::write(
            root.join("workspaces.json"),
            serde_json::to_string(&ws_json).unwrap(),
        )
        .expect("write ws");

        let mut human_store = annotations::AnnotationStore::new("Speckled Band", 16);
        human_store.add(
            2,
            AnnotKind::Highlight,
            HighlightColor::Amber,
            NormRect { x0: 0.1, y0: 0.2, x1: 0.3, y1: 0.23 },
            "speckled",
            "moteado",
            1_700_000_200_000,
        );
        annotations::save(&annot_dir, fake_pdf, &mut human_store).expect("save human");

        let (_, _) = annotations::transact_layer(&annot_dir, fake_pdf, "dash", |s| {
            s.title = "Speckled Band".into();
            s.page_count = 16;
            s.add(
                2,
                AnnotKind::Highlight,
                HighlightColor::Sky,
                NormRect { x0: 0.1, y0: 0.2, x1: 0.3, y1: 0.23 },
                "ventilator",
                "rejilla de ventilacion",
                1_700_000_500_000,
            );
            Ok(())
        })
        .expect("save dash");

        let all = collect_recent_entries(&annot_dir, &ByFilter::All, Some(1), 10, 1_700_000_600_000);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].annotation.quote, "ventilator");
        assert_eq!(all[0].layer, "dash");
        assert_eq!(all[0].doc.title, "The Speckled Band");
        assert_eq!(all[0].doc.pdf_path.as_deref(), Some(fake_pdf));
        assert_eq!(all[0].doc.workspaces, vec!["Ingles"]);

        let top1 = collect_recent_entries(&annot_dir, &ByFilter::All, Some(1), 1, 1_700_000_600_000);
        assert_eq!(top1.len(), 1);
        assert_eq!(top1[0].annotation.quote, "ventilator");

        // Regression fixtures: future version, invalid page, invalid color, and symlink must all be skipped.
        fs::write(
            annot_dir.join("0123456789abcdef.json"),
            r#"{"version":99,"title":"Future","page_count":1,"items":[{"id":1,"page":0,"kind":"highlight","color":"amber","rect":[0,0,1,1],"quote":"future","created_ms":1700000550000,"updated_ms":1700000550000}]}"#,
        )
        .expect("write future");
        fs::write(
            annot_dir.join("fedcba9876543210.json"),
            r#"{"version":2,"title":"Bad","page_count":1,"items":[{"id":1,"page":2147483647,"kind":"highlight","color":"amber","rect":[0,0,1,1],"quote":"overflow","created_ms":1700000550000,"updated_ms":1700000550000},{"id":2,"page":0,"kind":"highlight","color":"\u001b[31mred","rect":[0,0,1,1],"quote":"ansi","created_ms":1700000550000,"updated_ms":1700000550000}]}"#,
        )
        .expect("write invalid");
        #[cfg(unix)]
        {
            let linked = root.join("secret.json");
            fs::write(&linked, r#"{"version":2,"title":"Linked","page_count":1,"items":[{"id":1,"page":0,"kind":"highlight","color":"amber","rect":[0,0,1,1],"quote":"secret","created_ms":1700000550000,"updated_ms":1700000550000}]}"#).expect("write linked");
            std::os::unix::fs::symlink(&linked, annot_dir.join("aaaaaaaaaaaaaaaa.json")).expect("symlink");
        }

        let after_bad = collect_recent_entries(&annot_dir, &ByFilter::All, Some(1), 10, 1_700_000_600_000);
        assert_eq!(after_bad.len(), 2, "invalid version/page/color/symlink must be ignored");

        let human_only = collect_recent_entries(&annot_dir, &ByFilter::Human, Some(1), 10, 1_700_000_600_000);
        assert_eq!(human_only.len(), 1);
        assert_eq!(human_only[0].annotation.quote, "speckled");
        assert_eq!(human_only[0].annotation.note, "moteado");

        let _ = fs::remove_dir_all(&root);
    }
}
