mod annot_cli;
mod annotations;
mod burst;
mod cancel;
mod compile;
mod ctl;
mod diagram;
mod doc;
mod doctor;
mod epub;
mod fetch_worker;
mod handoff;
mod hints;
mod history;
mod html_md;
mod kitty;
mod layout;
mod links;
mod modes;
mod opener;
mod paths;
mod reader;
mod recolor;
mod rex;
mod scroll;
mod setup;
mod shelf;
mod skills;
mod source;
mod state;
mod term_text;
mod theme;
mod ui;
mod web_article;

use std::fs;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, bail};
use clap::{Parser, Subcommand};

use crate::annot_cli::CliExit;

#[derive(Parser)]
#[command(
    name = "hoja",
    version,
    about = "Terminal reader for PDFs, arXiv papers, web articles, EPUB, Typst, and LaTeX built for you and your coding agent",
    subcommand_precedence_over_arg = true
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    #[arg(
        value_name = "SOURCE",
        help = "PDF, .tex, .md, .typ, .mmd, .dot, .epub path, http(s) PDF or article URL, arXiv ID or URL"
    )]
    sources: Vec<String>,

    #[arg(
        long,
        help = "Start in original paper colors instead of terminal theme"
    )]
    paper: bool,

    #[arg(
        short = 'w',
        long,
        help = "Watch local .tex, .md, .typ, or .pdf for changes and reload live"
    )]
    watch: bool,

    #[arg(
        long,
        value_name = "PASS",
        help = "Password for encrypted PDFs (or set HOJA_PDF_PASSWORD)"
    )]
    password: Option<String>,

    #[arg(long, help = "Print extracted text to stdout for coding agents")]
    text: bool,

    #[arg(long, help = "Render a page to PNG headlessly for coding agents")]
    png: bool,

    #[arg(short = 'p', long, help = "1-based page number for --text or --png")]
    page: Option<i32>,

    #[arg(short = 'o', long, help = "Output PNG path for --png")]
    output: Option<PathBuf>,

    #[arg(long, default_value_t = 1600, help = "Target pixel width for --png")]
    width: u32,

    #[arg(
        long,
        help = "Show live FPS, frame time, and Kitty transport in the status bar"
    )]
    perf: bool,
}

#[derive(Subcommand)]
enum Commands {
    #[command(about = "Download and verify pinned libpdfium into ~/.cache/hoja/lib")]
    Setup {
        #[arg(long, help = "Re-download even if libpdfium is already installed")]
        force: bool,
    },
    #[command(about = "Inspect terminal graphics, OSC theme, pdfium, tectonic, and typst")]
    Doctor,
    #[command(about = "Install or remove the Rex terminal Lua plugin")]
    Rex {
        #[command(subcommand)]
        action: RexAction,
    },
    #[command(about = "Read and write annotations as an agent")]
    Annot {
        #[command(subcommand)]
        action: annot_cli::AnnotAction,
    },
    #[command(about = "Drive a running hoja reader through its control socket")]
    Ctl {
        #[command(subcommand)]
        action: CtlAction,
    },
    #[command(about = "Read the embedded hoja skills")]
    Skills {
        #[command(subcommand)]
        action: SkillsAction,
    },
    #[command(about = "Scan, stage, and open Mermaid or Graphviz diagrams from text or clipboard")]
    Diagram {
        #[command(subcommand)]
        action: DiagramAction,
    },
    #[command(
        name = "epub-pdf",
        about = "Compile a local EPUB book into a cached paginated PDF"
    )]
    EpubPdf {
        #[arg(value_name = "PATH", help = "Path to the local .epub file")]
        path: PathBuf,
        #[arg(long, help = "Machine readable JSON output")]
        json: bool,
    },
}

#[derive(Subcommand)]
enum RexAction {
    #[command(about = "Install lua/hoja/init.lua and register it in ~/.config/rex/init.lua")]
    Install,
    #[command(about = "Remove the hoja Rex plugin registration")]
    Uninstall,
}

#[derive(Subcommand)]
enum CtlAction {
    #[command(about = "List live readers")]
    Ls {
        #[arg(long, help = "Machine readable output")]
        json: bool,
    },
    #[command(about = "Show reader and stack state")]
    Status {
        #[arg(long, value_name = "PID", help = "Target a specific reader")]
        pid: Option<u32>,
        #[arg(
            long,
            value_name = "BLOCK",
            help = "Target the reader anchored to this block"
        )]
        block: Option<String>,
        #[arg(long, help = "Machine readable output")]
        json: bool,
    },
    #[command(about = "Open a document in a running reader")]
    Open {
        #[arg(value_name = "TARGET", help = "PDF path, arXiv ID, or URL")]
        target: String,
        #[arg(long, help = "Focus the reader pane after opening")]
        focus: bool,
        #[arg(short = 'p', long, value_name = "N", help = "1-based page to show")]
        page: Option<i32>,
        #[arg(long, value_name = "PHRASE", help = "Highlight a phrase after opening")]
        find: Option<String>,
        #[arg(long, value_name = "AUTHOR", help = "Who asked for the open")]
        by: Option<String>,
        #[arg(long, value_name = "PID", help = "Target a specific reader")]
        pid: Option<u32>,
        #[arg(
            long,
            value_name = "BLOCK",
            help = "Target the reader anchored to this block"
        )]
        block: Option<String>,
        #[arg(long, help = "Machine readable output")]
        json: bool,
    },
    #[command(about = "Switch the active document")]
    Switch {
        #[arg(value_name = "QUERY", help = "1-based index or title substring")]
        query: String,
        #[arg(long, value_name = "PID", help = "Target a specific reader")]
        pid: Option<u32>,
        #[arg(
            long,
            value_name = "BLOCK",
            help = "Target the reader anchored to this block"
        )]
        block: Option<String>,
        #[arg(long, help = "Machine readable output")]
        json: bool,
    },
    #[command(about = "Close a document, or the active one")]
    Close {
        #[arg(value_name = "QUERY", help = "1-based index or title substring")]
        query: Option<String>,
        #[arg(long, value_name = "PID", help = "Target a specific reader")]
        pid: Option<u32>,
        #[arg(
            long,
            value_name = "BLOCK",
            help = "Target the reader anchored to this block"
        )]
        block: Option<String>,
        #[arg(long, help = "Machine readable output")]
        json: bool,
    },
    #[command(about = "Jump to a page")]
    Goto {
        #[arg(short = 'p', long, value_name = "N", help = "1-based page")]
        page: i32,
        #[arg(
            long,
            value_name = "FRAC",
            help = "Optional vertical position inside the page"
        )]
        y: Option<f32>,
        #[arg(
            long,
            value_name = "DOC",
            help = "Target document, defaults to the active one"
        )]
        doc: Option<String>,
        #[arg(long, value_name = "PID", help = "Target a specific reader")]
        pid: Option<u32>,
        #[arg(
            long,
            value_name = "BLOCK",
            help = "Target the reader anchored to this block"
        )]
        block: Option<String>,
        #[arg(long, help = "Machine readable output")]
        json: bool,
    },
    #[command(about = "Peek at the active page as text or PNG")]
    Peek {
        #[arg(long, help = "Print page text")]
        text: bool,
        #[arg(
            long,
            help = "Write the page as PNG, needs -o to choose the destination"
        )]
        png: bool,
        #[arg(short = 'o', long, value_name = "PATH", help = "Output PNG path")]
        output: Option<PathBuf>,
        #[arg(long, help = "Overwrite an existing output file")]
        force: bool,
        #[arg(long, value_name = "PID", help = "Target a specific reader")]
        pid: Option<u32>,
        #[arg(
            long,
            value_name = "BLOCK",
            help = "Target the reader anchored to this block"
        )]
        block: Option<String>,
        #[arg(long, help = "Machine readable output")]
        json: bool,
    },
    #[command(about = "Search across all open documents in the live stack")]
    Search {
        #[arg(
            value_name = "QUERY",
            help = "Phrase to look for across open documents"
        )]
        query: String,
        #[arg(long, help = "Maximum hits to return (1..=200)")]
        limit: Option<usize>,
        #[arg(long, value_name = "PID", help = "Target a specific reader")]
        pid: Option<u32>,
        #[arg(
            long,
            value_name = "BLOCK",
            help = "Target the reader anchored to this block"
        )]
        block: Option<String>,
        #[arg(long, help = "Machine readable output")]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SkillsAction {
    #[command(about = "List installed skills")]
    List {
        #[arg(long, help = "Machine readable output")]
        json: bool,
    },
    #[command(about = "Print one skill body")]
    Get {
        #[arg(value_name = "NAME", help = "Skill name")]
        name: Option<String>,
        #[arg(long, help = "Append the full reference")]
        full: bool,
        #[arg(long, help = "Print every non-hidden skill")]
        all: bool,
        #[arg(long, help = "Machine readable output")]
        json: bool,
    },
}

#[derive(Subcommand)]
enum DiagramAction {
    #[command(about = "Extract Mermaid or Graphviz diagrams from stdin, a file, or clipboard")]
    Scan {
        #[arg(long, value_name = "PATH", help = "Read input text from a file instead of stdin")]
        file: Option<PathBuf>,
        #[arg(long, help = "Read input text from the system clipboard")]
        clipboard: bool,
        #[arg(long, help = "Machine readable JSON output")]
        json: bool,
    },
    #[command(about = "Stage a diagram to a private cache file and print its path")]
    Stage {
        #[arg(
            long,
            value_name = "KIND",
            help = "Treat input as raw diagram source (mermaid or dot)"
        )]
        kind: Option<String>,
        #[arg(long, value_name = "TITLE", help = "Optional title for the staged file")]
        title: Option<String>,
        #[arg(long, value_name = "PATH", help = "Read input text from a file instead of stdin")]
        file: Option<PathBuf>,
        #[arg(long, help = "Read input text from the system clipboard")]
        clipboard: bool,
        #[arg(
            long,
            default_value_t = 1,
            value_name = "N",
            help = "1-based newest-first diagram index when scanning"
        )]
        index: usize,
        #[arg(long, help = "Machine readable JSON output")]
        json: bool,
    },
    #[command(about = "Extract or stage a diagram and open it in hoja")]
    Open {
        #[arg(long, value_name = "PATH", help = "Read input text from a file")]
        file: Option<PathBuf>,
        #[arg(long, help = "Read input text from the system clipboard")]
        clipboard: bool,
        #[arg(
            long,
            default_value_t = 1,
            value_name = "N",
            help = "1-based newest-first diagram index"
        )]
        index: usize,
        #[arg(long, help = "Start in original paper colors instead of terminal theme")]
        paper: bool,
        #[arg(long, help = "Show live FPS, frame time, and Kitty transport in the status bar")]
        perf: bool,
    },
}

fn display_text(text: &str, is_tty: bool) -> String {
    if is_tty {
        term_text::sanitize_multiline(text)
    } else {
        text.to_string()
    }
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            if let Some(exit) = err.downcast_ref::<CliExit>() {
                exit.emit();
                return std::process::ExitCode::from(exit.code);
            }
            let msg = format!("{err:#}");
            if std::io::stderr().is_terminal() {
                eprintln!("Error: {}", term_text::sanitize_multiline(&msg));
            } else {
                eprintln!("Error: {msg}");
            }
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Some(Commands::Setup { force }) => {
            setup::run_setup(force)?;
        }
        Some(Commands::Doctor) => doctor::run_doctor()?,
        Some(Commands::Rex { action }) => match action {
            RexAction::Install => rex::install_rex_plugin()?,
            RexAction::Uninstall => rex::uninstall_rex_plugin()?,
        },
        Some(Commands::Annot { action }) => annot_cli::run(action)?,
        Some(Commands::Ctl { action }) => run_ctl(action)?,
        Some(Commands::Skills { action }) => match action {
            SkillsAction::List { json } => skills::run_list(json)?,
            SkillsAction::Get {
                name,
                full,
                all,
                json,
            } => skills::run_get(name.as_deref(), full, all, json)?,
        },
        Some(Commands::Diagram { action }) => run_diagram(action)?,
        Some(Commands::EpubPdf { path, json }) => {
            let outcome = web_article::epub_to_pdf(&path, None)?;
            if json {
                let payload = serde_json::json!({
                    "pdf_path": outcome.pdf_path.to_string_lossy(),
                    "title": outcome.title,
                });
                println!("{}", serde_json::to_string(&payload)?);
            } else {
                println!("{}", outcome.pdf_path.display());
            }
        }
        None => run_documents(cli)?,
    }

    Ok(())
}

fn read_tail_from_reader<R: Read>(mut reader: R, tail_cap: usize, total_cap: usize) -> Result<String> {
    let mut ring = std::collections::VecDeque::with_capacity(tail_cap.min(64 * 1024));
    let mut chunk = [0u8; 32 * 1024];
    let mut total = 0usize;
    loop {
        let n = reader.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n);
        if total > total_cap {
            bail!("input exceeded maximum stream size of {total_cap} bytes");
        }
        if n >= tail_cap {
            ring.clear();
            ring.extend(&chunk[n - tail_cap..n]);
        } else {
            let overflow = ring.len().saturating_add(n).saturating_sub(tail_cap);
            if overflow > 0 {
                ring.drain(..overflow);
            }
            ring.extend(&chunk[..n]);
        }
    }
    let bytes: Vec<u8> = ring.into_iter().collect();
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn read_exact_bounded<R: Read>(reader: R, max_bytes: usize, label: &str) -> Result<String> {
    let mut buf = Vec::new();
    reader
        .take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut buf)?;
    if buf.len() > max_bytes {
        bail!("{label} exceeds the {max_bytes} byte limit");
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn read_diagram_input(file: Option<&Path>, clipboard: bool, keep_tail: bool) -> Result<String> {
    if clipboard && file.is_some() {
        bail!("pass at most one of --file or --clipboard");
    }
    if clipboard {
        return diagram::read_clipboard();
    }
    let total_stream_cap = 64 * 1024 * 1024;
    if let Some(path) = file {
        let file = fs::File::open(path)?;
        return if keep_tail {
            read_tail_from_reader(file, diagram::MAX_SCAN_BYTES, total_stream_cap)
        } else {
            read_exact_bounded(file, diagram::MAX_DIAGRAM_BYTES, &path.display().to_string())
        };
    }
    if std::io::stdin().is_terminal() {
        bail!("no input on stdin; pipe text, or pass --file <path> or --clipboard");
    }
    if keep_tail {
        read_tail_from_reader(std::io::stdin().lock(), diagram::MAX_SCAN_BYTES, total_stream_cap)
    } else {
        read_exact_bounded(std::io::stdin().lock(), diagram::MAX_DIAGRAM_BYTES, "stdin")
    }
}

fn run_diagram(action: DiagramAction) -> Result<()> {
    match action {
        DiagramAction::Scan {
            file,
            clipboard,
            json,
        } => {
            let input = read_diagram_input(file.as_deref(), clipboard, true)?;
            let diagrams = diagram::extract_diagrams(&input);
            if json {
                let payload = serde_json::json!({
                    "count": diagrams.len(),
                    "diagrams": diagrams,
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else if diagrams.is_empty() {
                println!("no Mermaid or Graphviz diagrams found");
            } else {
                let is_tty = std::io::stdout().is_terminal();
                for item in &diagrams {
                    let line = format!("{:>2}. {}  ({})", item.index, item.title, item.subtitle);
                    println!("{}", display_text(&line, is_tty));
                }
            }
            Ok(())
        }
        DiagramAction::Stage {
            kind,
            title,
            file,
            clipboard,
            index,
            json,
        } => {
            let keep_tail = kind.is_none();
            let input = read_diagram_input(file.as_deref(), clipboard, keep_tail)?;
            let staged = if let Some(raw_kind) = kind {
                let parsed_kind = diagram::DiagramKind::from_lang(&raw_kind).ok_or_else(|| {
                    anyhow::anyhow!("unsupported diagram kind `{raw_kind}` (use mermaid or dot)")
                })?;
                diagram::stage_diagram(parsed_kind, &input, title.as_deref())?
            } else {
                let diagrams = diagram::extract_diagrams(&input);
                if diagrams.is_empty() {
                    bail!("no Mermaid or Graphviz diagrams found");
                }
                if index == 0 || index > diagrams.len() {
                    bail!("diagram index {index} out of range (1..={})", diagrams.len());
                }
                let chosen = &diagrams[index - 1];
                diagram::stage_diagram(
                    chosen.kind,
                    &chosen.source,
                    title.as_deref().or(Some(chosen.title.as_str())),
                )?
            };
            diagram::prune_old_staged_diagrams(64);
            if json {
                println!("{}", serde_json::to_string_pretty(&staged)?);
            } else {
                println!("{}", staged.path.display());
            }
            Ok(())
        }
        DiagramAction::Open {
            file,
            clipboard,
            index,
            paper,
            perf,
        } => {
            let use_clipboard = clipboard || (file.is_none() && std::io::stdin().is_terminal());
            let input = read_diagram_input(file.as_deref(), use_clipboard, true)?;
            let diagrams = diagram::extract_diagrams(&input);
            if diagrams.is_empty() {
                bail!("no Mermaid or Graphviz diagrams found");
            }
            if index == 0 || index > diagrams.len() {
                bail!("diagram index {index} out of range (1..={})", diagrams.len());
            }
            let chosen = &diagrams[index - 1];
            let staged = diagram::stage_diagram(chosen.kind, &chosen.source, Some(&chosen.title))?;
            diagram::prune_old_staged_diagrams(64);
            let resolved = source::resolve_source(&staged.path.to_string_lossy())?;
            reader::run_reader(&[resolved], paper, false, None, perf)
        }
    }
}

fn run_documents(cli: Cli) -> Result<()> {
    let Some(raw_source) = cli.sources.first().cloned() else {
        bail!(
            "usage: hoja <file.pdf|file.tex|file.md|file.typ|file.mmd|file.dot|arxiv-id|url> | hoja diagram | hoja annot | hoja ctl | hoja skills | hoja setup | hoja doctor"
        );
    };
    let password = cli.password.or_else(|| {
        std::env::var("HOJA_PDF_PASSWORD")
            .ok()
            .filter(|s| !s.is_empty())
    });
    let single_shot = cli.text || cli.png;
    let mut resolved_sources: Vec<source::ResolvedSource> = Vec::with_capacity(cli.sources.len());
    if single_shot {
        resolved_sources.push(source::resolve_source(&raw_source)?);
    } else {
        for raw in &cli.sources {
            resolved_sources.push(source::resolve_source(raw)?);
        }
    }
    let resolved = resolved_sources
        .first()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("no sources"))?;
    if cli.text {
        let engine = doc::PdfEngine::load()?;
        let pdf = engine.open(&resolved.pdf_path, password.as_deref())?;
        let total = pdf.pages().len();
        let is_tty = std::io::stdout().is_terminal();
        if let Some(p) = cli.page {
            if p < 1 || p > total {
                bail!("page {p} out of range (1..={total})");
            }
            let text = doc::extract_page_text(&pdf, p - 1)?;
            print!("{}", display_text(&text, is_tty));
        } else {
            for idx in 0..total {
                println!("--- page {} ---", idx + 1);
                let text = doc::extract_page_text(&pdf, idx)?;
                println!("{}", display_text(&text, is_tty));
            }
        }
        return Ok(());
    }
    if cli.png {
        let out_path = cli
            .output
            .ok_or_else(|| anyhow::anyhow!("--png requires -o <output.png>"))?;
        let engine = doc::PdfEngine::load()?;
        let pdf = engine.open(&resolved.pdf_path, password.as_deref())?;
        let total = pdf.pages().len();
        let p = cli.page.unwrap_or(1);
        if p < 1 || p > total {
            bail!("page {p} out of range (1..={total})");
        }
        doc::export_page_png(&pdf, p - 1, cli.width, &out_path)?;
        println!("{}", out_path.display());
        return Ok(());
    }
    reader::run_reader(&resolved_sources, cli.paper, cli.watch, password, cli.perf)
}

fn work_dir() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn resolve_reader(
    pid: Option<u32>,
    block: Option<&str>,
    json: bool,
) -> Result<ctl::LiveReaderEntry> {
    let run_dir = annot_cli::existing_run_dir().ok_or_else(|| {
        annot_cli::exit_no_live_reader(json, "no live hoja reader; start hoja first")
    })?;
    let block = block
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    ctl::resolve_target_reader(&run_dir, pid, block.as_deref(), &work_dir()).ok_or_else(|| {
        annot_cli::exit_no_live_reader(
            json,
            "no live hoja reader matched this directory, anchor block, or pid",
        )
    })
}

fn send_reader(
    reader: &ctl::LiveReaderEntry,
    request: &ctl::CtlRequest,
    json: bool,
) -> Result<ctl::CtlResponse> {
    let run_dir = annot_cli::existing_run_dir().ok_or_else(|| {
        annot_cli::exit_no_live_reader(json, "no live hoja reader; start hoja first")
    })?;
    let response = ctl::send_request_to_pid(&run_dir, reader.pid, request).map_err(|err| {
        annot_cli::exit_error(json, format!("could not reach the reader: {err:#}"))
    })?;
    if !response.ok {
        let message = response
            .error
            .unwrap_or_else(|| "the reader rejected the request".to_string());
        return Err(annot_cli::exit_error(json, message));
    }
    Ok(response)
}

fn reader_json(reader: &ctl::LiveReaderEntry) -> serde_json::Value {
    serde_json::json!({
        "pid": reader.pid,
        "socket": reader.sock_path,
        "stack_key": reader.stack_key,
        "stack_name": reader.stack_name,
        "repo_root": reader.repo_root,
        "cwd": reader.cwd,
        "rex_block": reader.rex_block,
        "anchor_block": reader.anchor_block,
        "active_title": reader.active_title,
        "doc_count": reader.doc_count,
        "started_ms": reader.started_ms,
        "last_focus_ms": reader.last_focus_ms,
    })
}

fn print_response(response: &ctl::CtlResponse, json: bool, human: &str) -> Result<()> {
    if json {
        let payload = response
            .data
            .clone()
            .unwrap_or_else(|| serde_json::json!({"ok": true}));
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        println!("{human}");
    }
    Ok(())
}

fn run_ctl(action: CtlAction) -> Result<()> {
    match action {
        CtlAction::Ls { json } => ctl_ls(json),
        CtlAction::Status { pid, block, json } => ctl_status(pid, block.as_deref(), json),
        CtlAction::Open {
            target,
            focus,
            page,
            find,
            by,
            pid,
            block,
            json,
        } => {
            let reader = resolve_reader(pid, block.as_deref(), json)?;
            let request = ctl::CtlRequest::Open {
                target: target.clone(),
                focus,
                page,
                find,
                by,
            };
            let response = send_reader(&reader, &request, json)?;
            let human = format!(
                "opened {} in reader {}",
                term_text::sanitize(&target, 120),
                reader.pid
            );
            print_response(&response, json, &human)
        }
        CtlAction::Switch {
            query,
            pid,
            block,
            json,
        } => {
            let reader = resolve_reader(pid, block.as_deref(), json)?;
            let request = ctl::CtlRequest::Switch {
                query: query.clone(),
            };
            let response = send_reader(&reader, &request, json)?;
            let human = format!(
                "switched reader {} to {}",
                reader.pid,
                term_text::sanitize(&query, 120)
            );
            print_response(&response, json, &human)
        }
        CtlAction::Close {
            query,
            pid,
            block,
            json,
        } => {
            let reader = resolve_reader(pid, block.as_deref(), json)?;
            let request = ctl::CtlRequest::Close {
                query: query.clone(),
            };
            let response = send_reader(&reader, &request, json)?;
            let human = match query {
                Some(query) => format!(
                    "closed {} in reader {}",
                    term_text::sanitize(&query, 120),
                    reader.pid
                ),
                None => format!("closed the active document in reader {}", reader.pid),
            };
            print_response(&response, json, &human)
        }
        CtlAction::Goto {
            page,
            y,
            doc,
            pid,
            block,
            json,
        } => {
            let reader = resolve_reader(pid, block.as_deref(), json)?;
            let request = ctl::CtlRequest::Goto { page, y, doc };
            let response = send_reader(&reader, &request, json)?;
            let human = format!("reader {} moved to page {page}", reader.pid);
            print_response(&response, json, &human)
        }
        CtlAction::Peek {
            text,
            png,
            output,
            force,
            pid,
            block,
            json,
        } => {
            if text == png {
                return Err(annot_cli::exit_error(
                    json,
                    "pass exactly one of --text or --png",
                ));
            }
            let reader = resolve_reader(pid, block.as_deref(), json)?;
            let mode = if text { "text" } else { "png" };
            let request = ctl::CtlRequest::Peek {
                mode: mode.to_string(),
                out: None,
            };
            let response = send_reader(&reader, &request, json)?;
            let data = response.data.unwrap_or_else(|| serde_json::json!({}));
            if text {
                if json {
                    println!("{}", serde_json::to_string_pretty(&data)?);
                } else {
                    let body = data
                        .get("text")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default();
                    print!("{}", display_text(body, std::io::stdout().is_terminal()));
                }
                return Ok(());
            }
            let source = data
                .get("path")
                .and_then(|value| value.as_str())
                .map(PathBuf::from)
                .ok_or_else(|| {
                    annot_cli::exit_error(json, "the reader did not report a PNG path")
                })?;
            let Some(dest) = output else {
                if json {
                    println!("{}", serde_json::to_string_pretty(&data)?);
                } else {
                    println!("{}", source.display());
                }
                return Ok(());
            };
            let dest = copy_private_file(&source, &dest, force, json)?;
            if json {
                let mut payload = data;
                if let Some(map) = payload.as_object_mut() {
                    map.insert(
                        "path".to_string(),
                        serde_json::json!(dest.to_string_lossy()),
                    );
                }
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                println!("{}", dest.display());
            }
            Ok(())
        }
        CtlAction::Search {
            query,
            limit,
            pid,
            block,
            json,
        } => {
            let trimmed = query.trim();
            if trimmed.is_empty() {
                return Err(annot_cli::exit_error(
                    json,
                    "search query must not be empty",
                ));
            }
            if trimmed.chars().count() > 200 {
                return Err(annot_cli::exit_error(
                    json,
                    "search query exceeds 200 characters",
                ));
            }
            let clamped_limit = limit.map(|n| n.clamp(1, 200));
            let reader = resolve_reader(pid, block.as_deref(), json)?;
            let request = ctl::CtlRequest::Search {
                query: trimmed.to_string(),
                limit: clamped_limit,
            };
            let response = ctl::send_request_with_timeout(
                Path::new(&reader.sock_path),
                &request,
                Duration::from_millis(ctl::SEARCH_TIMEOUT_MS),
            )
            .map_err(|err| {
                annot_cli::exit_error(json, format!("could not reach the reader: {err:#}"))
            })?;
            if !response.ok {
                let message = response
                    .error
                    .unwrap_or_else(|| "the reader rejected the request".to_string());
                return Err(annot_cli::exit_error(json, message));
            }
            let data = response.data.unwrap_or_else(|| serde_json::json!({}));
            if json {
                println!("{}", serde_json::to_string_pretty(&data)?);
                return Ok(());
            }
            print_search_hits(&data, trimmed);
            Ok(())
        }
    }
}

fn print_search_hits(data: &serde_json::Value, query: &str) {
    let hits = data
        .get("hits")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    if hits.is_empty() {
        println!("no matches for \"{}\"", term_text::sanitize(query, 200));
    }
    for (index, hit) in hits.iter().enumerate() {
        let doc_num = hit
            .get("index")
            .and_then(|value| value.as_u64())
            .unwrap_or((index + 1) as u64);
        let title = hit
            .get("display_title")
            .or_else(|| hit.get("title"))
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        let page = hit
            .get("page_1")
            .or_else(|| hit.get("page"))
            .and_then(|value| value.as_u64())
            .unwrap_or(1);
        let snippet = hit
            .get("snippet")
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        println!(
            "[{}] {} · p {} · {}",
            doc_num,
            term_text::sanitize(title, 120),
            page,
            term_text::sanitize(snippet, 240)
        );
    }
    if data
        .get("truncated")
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
    {
        let searched = data
            .get("searched_docs")
            .and_then(|value| value.as_u64())
            .unwrap_or(0);
        println!("(truncated; searched {searched} docs)");
    }
}

fn copy_private_file(source: &Path, dest: &Path, force: bool, json: bool) -> Result<PathBuf> {
    use std::os::unix::fs::OpenOptionsExt;
    let dest = if dest.is_absolute() {
        dest.to_path_buf()
    } else {
        work_dir().join(dest)
    };
    if let Ok(meta) = fs::symlink_metadata(&dest) {
        if meta.file_type().is_symlink() {
            return Err(annot_cli::exit_error(
                json,
                format!(
                    "{} is a symlink; refusing to write through it",
                    dest.display()
                ),
            ));
        }
        if meta.is_dir() {
            return Err(annot_cli::exit_error(
                json,
                format!("{} is a directory", dest.display()),
            ));
        }
    }
    let mut opts = fs::OpenOptions::new();
    opts.write(true).mode(0o600).custom_flags(libc::O_NOFOLLOW);
    if force {
        opts.create(true).truncate(true);
    } else {
        opts.create_new(true);
    }
    let mut file = opts.open(&dest).map_err(|err| {
        if err.kind() == std::io::ErrorKind::AlreadyExists {
            annot_cli::exit_error(
                json,
                format!(
                    "{} already exists; pass --force to overwrite",
                    dest.display()
                ),
            )
        } else {
            annot_cli::exit_error(json, format!("could not write {}: {err}", dest.display()))
        }
    })?;
    let bytes = fs::read(source).map_err(|err| {
        annot_cli::exit_error(json, format!("could not read {}: {err}", source.display()))
    })?;
    file.write_all(&bytes).map_err(|err| {
        annot_cli::exit_error(json, format!("could not write {}: {err}", dest.display()))
    })?;
    let _ = file.sync_all();
    Ok(dest)
}

fn ctl_ls(json: bool) -> Result<()> {
    let readers = annot_cli::existing_run_dir()
        .map(|dir| ctl::list_live_readers(&dir))
        .unwrap_or_default();
    if json {
        let payload: Vec<serde_json::Value> = readers.iter().map(reader_json).collect();
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    if readers.is_empty() {
        eprintln!("no live hoja readers");
        return Ok(());
    }
    for reader in &readers {
        println!(
            "{}  {}  {}  {} docs  {}",
            reader.pid,
            reader.stack_name,
            term_text::sanitize(&reader.active_title, 60),
            reader.doc_count,
            reader.repo_root
        );
    }
    Ok(())
}

fn ctl_status(pid: Option<u32>, block: Option<&str>, json: bool) -> Result<()> {
    let reader = resolve_reader(pid, block, json)?;
    let response = send_reader(&reader, &ctl::CtlRequest::Status, json)?;
    let human = format!(
        "pid {}  stack {}  anchor {}  {} docs  {}",
        reader.pid,
        reader.stack_name,
        reader.anchor_block.as_deref().unwrap_or("-"),
        reader.doc_count,
        term_text::sanitize(&reader.active_title, 60)
    );
    print_response(&response, json, &human)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hoja-main-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn cli_parses_subcommands_before_positional_sources() {
        let cli = Cli::try_parse_from(["hoja", "ctl", "ls"]).expect("ctl ls parses");
        assert!(matches!(cli.command, Some(Commands::Ctl { .. })));
        assert!(cli.sources.is_empty());

        let cli = Cli::try_parse_from(["hoja", "annot", "ls", "--json"]).expect("annot ls parses");
        assert!(matches!(cli.command, Some(Commands::Annot { .. })));

        let cli = Cli::try_parse_from(["hoja", "ctl", "peek", "--png", "-o", "out.png", "--force"])
            .expect("peek parses");
        assert!(matches!(cli.command, Some(Commands::Ctl { .. })));

        let cli = Cli::try_parse_from(["hoja", "a.pdf", "b.pdf"]).expect("multi source parses");
        assert!(cli.command.is_none());
        assert_eq!(cli.sources, vec!["a.pdf".to_string(), "b.pdf".to_string()]);

        let cli = Cli::try_parse_from(["hoja", "diagram", "scan", "--clipboard", "--json"])
            .expect("diagram scan parses");
        assert!(matches!(
            cli.command,
            Some(Commands::Diagram {
                action: DiagramAction::Scan {
                    file: None,
                    clipboard: true,
                    json: true,
                }
            })
        ));

        let cli = Cli::try_parse_from([
            "hoja",
            "diagram",
            "stage",
            "--kind",
            "mermaid",
            "--title",
            "Events",
            "--json",
        ])
        .expect("diagram stage parses");
        assert!(matches!(
            cli.command,
            Some(Commands::Diagram {
                action: DiagramAction::Stage {
                    kind: Some(_),
                    title: Some(_),
                    json: true,
                    ..
                }
            })
        ));
    }

    #[test]
    fn read_tail_from_reader_preserves_newest_diagram_past_cap() {
        let mut payload = vec![b'x'; 2_200_000];
        payload.extend_from_slice(b"\n```mermaid\nflowchart LR\n  TailA --> TailB\n```\n");
        let tail = read_tail_from_reader(payload.as_slice(), diagram::MAX_SCAN_BYTES, 8_000_000)
            .expect("tail reads");
        let found = diagram::extract_diagrams(&tail);
        assert_eq!(found.len(), 1);
        assert!(found[0].source.contains("TailA --> TailB"));

        let err = read_exact_bounded(payload.as_slice(), diagram::MAX_DIAGRAM_BYTES, "stdin")
            .expect_err("oversized raw input rejected");
        assert!(err.to_string().contains("limit"));
    }

    #[test]
    fn cli_parses_ctl_search_and_annot_export() {
        let cli = Cli::try_parse_from([
            "hoja",
            "ctl",
            "search",
            "attention",
            "--limit",
            "50",
            "--json",
        ])
        .expect("ctl search parses");
        assert!(cli.sources.is_empty());
        match cli.command {
            Some(Commands::Ctl {
                action:
                    CtlAction::Search {
                        query,
                        limit,
                        pid,
                        block,
                        json,
                    },
            }) => {
                assert_eq!(query, "attention");
                assert_eq!(limit, Some(50));
                assert!(pid.is_none());
                assert!(block.is_none());
                assert!(json);
            }
            _ => panic!("expected ctl search"),
        }

        let cli = Cli::try_parse_from([
            "hoja",
            "annot",
            "export",
            "--active",
            "--obsidian",
            "-o",
            "/tmp/x.md",
            "--include-agent",
            "--force",
        ])
        .expect("annot export parses");
        assert!(cli.sources.is_empty());
        match cli.command {
            Some(Commands::Annot {
                action:
                    annot_cli::AnnotAction::Export {
                        target,
                        active,
                        obsidian,
                        output,
                        include_agent,
                        force,
                        json,
                    },
            }) => {
                assert!(target.is_none());
                assert!(active);
                assert!(obsidian);
                assert_eq!(output.as_deref(), Some(Path::new("/tmp/x.md")));
                assert!(include_agent);
                assert!(force);
                assert!(!json);
            }
            _ => panic!("expected annot export"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn copy_private_file_refuses_overwrite_and_symlink() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = temp_dir("peek");
        let source = tmp.join("source.png");
        fs::write(&source, b"png-bytes").expect("source");

        let dest = tmp.join("out.png");
        let written = copy_private_file(&source, &dest, false, true).expect("copy");
        assert_eq!(written, dest);
        assert_eq!(fs::read(&dest).expect("read dest"), b"png-bytes");
        let mode = fs::metadata(&dest).expect("dest meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        let err = copy_private_file(&source, &dest, false, true).expect_err("no overwrite");
        assert!(format!("{err:#}").contains("already exists"), "{err:#}");
        assert_eq!(fs::read(&dest).expect("read dest"), b"png-bytes");

        copy_private_file(&source, &dest, true, true).expect("forced overwrite");

        let link = tmp.join("link.png");
        std::os::unix::fs::symlink(&dest, &link).expect("symlink");
        let err = copy_private_file(&source, &link, true, true).expect_err("no symlink write");
        assert!(format!("{err:#}").contains("symlink"), "{err:#}");

        let _ = fs::remove_dir_all(&tmp);
    }
}
