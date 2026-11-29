use std::io::{self, IsTerminal, Write};
use std::process::Command;
use std::time::Duration;

use anyhow::Result;

use crate::kitty::{
    TerminalMetrics, present_rgba_direct, probe_kitty_graphics, probe_kitty_transport,
};
use crate::setup::find_pdfium_lib;
use crate::theme::{ThemeSource, probe_theme};

fn command_version(bin: &str) -> Option<String> {
    let out = Command::new(bin).arg("--version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Some(text.lines().next().unwrap_or("").trim().to_string())
}

pub fn run_doctor() -> Result<()> {
    let term_program = std::env::var("TERM_PROGRAM").unwrap_or_else(|_| "unknown".into());
    let metrics = TerminalMetrics::query();
    let kitty_ok = probe_kitty_graphics(Duration::from_millis(150));
    let kitty_transport = if kitty_ok {
        probe_kitty_transport(Duration::from_millis(100))
    } else {
        crate::kitty::KittyTransport::Direct
    };
    let theme = probe_theme(Duration::from_millis(150));
    let pdfium = find_pdfium_lib();
    let tectonic = command_version("tectonic");
    let typst = command_version("typst");

    println!("hoja doctor");
    println!("-----------");
    println!("terminal:       {term_program}");
    println!(
        "pane:           {}x{} cells ({}x{} px, cell {}x{} px)",
        metrics.cols,
        metrics.rows,
        metrics.width_px,
        metrics.height_px,
        metrics.cell_w,
        metrics.cell_h
    );
    println!("kitty graphics: {}", if kitty_ok { "yes" } else { "no" });
    if kitty_ok {
        println!("kitty transport: {}", kitty_transport.label());
    }
    println!(
        "theme (osc):    {} (bg {} \x1b[48;2;{};{};{}m  \x1b[0m, fg {} \x1b[48;2;{};{};{}m  \x1b[0m)",
        match theme.source {
            ThemeSource::Osc => "detected",
            ThemeSource::Fallback => "fallback (no OSC 10/11 reply)",
        },
        theme.bg.hex(),
        theme.bg.r,
        theme.bg.g,
        theme.bg.b,
        theme.fg.hex(),
        theme.fg.r,
        theme.fg.g,
        theme.fg.b,
    );
    println!(
        "libpdfium:      {}",
        match &pdfium {
            Some(p) => format!("ok ({})", p.display()),
            None => "missing (run `hoja setup`)".to_string(),
        }
    );
    println!(
        "tectonic:       {}",
        tectonic
            .as_deref()
            .unwrap_or("missing (optional, for .tex)")
    );
    println!(
        "typst:          {}",
        typst
            .as_deref()
            .unwrap_or("missing (optional, for .md math)")
    );

    if kitty_ok && io::stdout().is_terminal() {
        let w = 64u32;
        let h = 32u32;
        let mut tile = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let idx = ((y * w + x) * 4) as usize;
                let border = x < 2 || y < 2 || x >= w - 2 || y >= h - 2;
                let c = if border { theme.fg } else { theme.bg };
                tile[idx] = c.r;
                tile[idx + 1] = c.g;
                tile[idx + 2] = c.b;
                tile[idx + 3] = 255;
            }
        }
        println!("\ntest tile:");
        let mut out = io::stdout();
        let (_, row) = crossterm::cursor::position().unwrap_or((0, 0));
        present_rgba_direct(&mut out, 9001, &tile, w, h, 0, row, 8, 2)?;
        writeln!(out, "\n")?;
        out.flush()?;
    }

    Ok(())
}
