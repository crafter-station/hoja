mod compile;
mod doc;
mod doctor;
mod handoff;
mod kitty;
mod layout;
mod reader;
mod recolor;
mod rex;
mod setup;
mod source;
mod state;
mod theme;

use std::path::PathBuf;

use anyhow::{Result, bail};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "hoja", version, about = "Theme-aware terminal paper and LaTeX reader")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    #[arg(
        value_name = "SOURCE",
        help = "PDF, .tex, .md path, arXiv ID (e.g. 1706.03762), or arXiv URL"
    )]
    source: Option<String>,

    #[arg(long, help = "Start in original paper colors instead of terminal theme")]
    paper: bool,

    #[arg(short = 'w', long, help = "Watch local .tex, .md, or .pdf for changes and reload live")]
    watch: bool,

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
}

#[derive(Subcommand)]
enum RexAction {
    #[command(about = "Install lua/hoja/init.lua and register it in ~/.config/rex/init.lua")]
    Install,
    #[command(about = "Remove the hoja Rex plugin registration")]
    Uninstall,
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Some(Commands::Setup { force }) => {
            setup::run_setup(force)?;
        }
        Some(Commands::Doctor) => {
            doctor::run_doctor()?;
        }
        Some(Commands::Rex { action }) => match action {
            RexAction::Install => rex::install_rex_plugin()?,
            RexAction::Uninstall => rex::uninstall_rex_plugin()?,
        },
        None => {
            let Some(raw_source) = cli.source else {
                bail!("usage: hoja <file.pdf|file.tex|file.md|arxiv-id|url> | hoja setup | hoja doctor");
            };
            let resolved = source::resolve_source(&raw_source)?;
            if cli.text {
                let engine = doc::PdfEngine::load()?;
                let pdf = engine.open(&resolved.pdf_path)?;
                let total = pdf.pages().len();
                if let Some(p) = cli.page {
                    if p < 1 || p > total {
                        bail!("page {p} out of range (1..={total})");
                    }
                    print!("{}", doc::extract_page_text(&pdf, p - 1)?);
                } else {
                    for idx in 0..total {
                        println!("--- page {} ---", idx + 1);
                        println!("{}", doc::extract_page_text(&pdf, idx)?);
                    }
                }
            } else if cli.png {
                let out_path = cli.output.ok_or_else(|| {
                    anyhow::anyhow!("--png requires -o <output.png>")
                })?;
                let engine = doc::PdfEngine::load()?;
                let pdf = engine.open(&resolved.pdf_path)?;
                let total = pdf.pages().len();
                let p = cli.page.unwrap_or(1);
                if p < 1 || p > total {
                    bail!("page {p} out of range (1..={total})");
                }
                doc::export_page_png(&pdf, p - 1, cli.width, &out_path)?;
                println!("{}", out_path.display());
            } else {
                reader::run_reader(&resolved, cli.paper, cli.watch)?;
            }
        }
    }

    Ok(())
}
