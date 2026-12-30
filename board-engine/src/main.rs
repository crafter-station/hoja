mod board_format;
mod bookmarks;
mod extract;
mod raster;
mod slug_pack;
mod text_boxes;

use std::fs::File;
use std::io::Read;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};

use crate::board_format::{BoardHeader, MAGIC, VERSION};

#[derive(Parser)]
#[command(name = "hoja-board", about = "Hoja.app Metal + Slug PDF board builder")]
struct Cli {
    #[command(subcommand)]
    cmd: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Extract a PDF into a zero-copy mmap `.hoja-board` bundle (Slug GPU curves + spatial layout).
    Build {
        /// Source PDF path.
        pdf: PathBuf,
        /// Output `.hoja-board` path.
        #[arg(short, long)]
        out: PathBuf,
        /// Optional page limit for quick tests.
        #[arg(long)]
        max_pages: Option<usize>,
        /// Max pages per horizontal sub-row within a chapter.
        #[arg(long, default_value_t = 96)]
        cols: u32,
    },
    /// Print header metrics of a `.hoja-board` bundle.
    Stats {
        board: PathBuf,
    },
    /// Render a single PDF page via PDFium to raw RGBA8 (for Hybrid PDFium/OKLab figures).
    Raster {
        pdf: PathBuf,
        page: u32,
        #[arg(long, default_value_t = 1200)]
        width: u32,
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Extract normalized [0..1] character boxes via PDFium as compact binary (HJTX) to stdout.
    TextBoxes {
        pdf: PathBuf,
        page: u32,
    },
    /// Persistent stdio server answering 0-based page index lines with `HJTX` character-box frames.
    TextServe {
        pdf: PathBuf,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Command::Build {
            pdf,
            out,
            max_pages,
            cols,
        } => {
            let stats = extract::build_board(&pdf, &out, max_pages, cols)?;
            println!("Built {}", out.display());
            println!("  pages            : {}", stats.pages);
            println!("  chapters         : {}", stats.chapters);
            println!("  unique_glyphs    : {}", stats.unique_glyphs);
            println!("  total_quad_curves: {}", stats.total_curves);
            println!("  glyph_instances  : {}", stats.glyph_instances);
            println!("  rect_instances   : {}", stats.rect_instances);
            println!("  line_silhouettes : {}", stats.line_rects);
            println!("  raster_regions   : {}", stats.raster_regions);
            println!("  unicode_chars    : {}", stats.total_unicode_chars);
            println!(
                "  curve_texture    : {}x{} RGBA32Float ({:.2} MiB)",
                stats.curve_tex_dim.0,
                stats.curve_tex_dim.1,
                (stats.curve_tex_dim.0 as f64 * stats.curve_tex_dim.1 as f64 * 16.0)
                    / (1024.0 * 1024.0)
            );
            println!(
                "  band_texture     : {}x{} RG16Uint ({:.2} MiB)",
                stats.band_tex_dim.0,
                stats.band_tex_dim.1,
                (stats.band_tex_dim.0 as f64 * stats.band_tex_dim.1 as f64 * 4.0)
                    / (1024.0 * 1024.0)
            );
            println!(
                "  bundle_size      : {:.2} MiB",
                stats.output_bytes as f64 / (1024.0 * 1024.0)
            );
            println!(
                "  timings          : extract {:.0}ms | pack+validate {:.0}ms | write {:.0}ms",
                stats.extract_ms, stats.pack_ms, stats.write_ms
            );
        }
        Command::Stats { board } => {
            let mut f = File::open(&board)
                .with_context(|| format!("failed to open {}", board.display()))?;
            let mut buf = vec![0u8; size_of::<BoardHeader>()];
            f.read_exact(&mut buf)?;
            let hdr: &BoardHeader = bytemuck::from_bytes(&buf);
            if hdr.magic != MAGIC || hdr.version != VERSION {
                bail!("invalid .hoja-board header");
            }
            println!("{hdr:#?}");
        }
        Command::Raster {
            pdf,
            page,
            width,
            out,
        } => {
            let (rgba, w, h) = raster::render_page_rgba(&pdf, page, width)?;
            std::fs::write(&out, &rgba)?;
            println!("Rendered page {page} -> {w}x{h} RGBA8 ({} bytes) to {}", rgba.len(), out.display());
        }
        Command::TextBoxes { pdf, page } => {
            text_boxes::write_page_text_boxes_stdout(&pdf, page)?;
        }
        Command::TextServe { pdf } => {
            text_boxes::serve_text_boxes(&pdf)?;
        }
    }
    Ok(())
}
