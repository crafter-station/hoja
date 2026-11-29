use std::io::{self, IsTerminal, Write};
use std::os::fd::AsRawFd;
use std::time::Duration;

use anyhow::Result;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use flate2::Compression;
use flate2::write::ZlibEncoder;

use crate::theme::read_tty_until;

#[derive(Debug, Clone, Copy)]
pub struct TerminalMetrics {
    pub cols: u16,
    pub rows: u16,
    pub width_px: u32,
    pub height_px: u32,
    pub cell_w: u32,
    pub cell_h: u32,
}

impl TerminalMetrics {
    pub fn query() -> Self {
        let mut ws = libc::winsize {
            ws_row: 0,
            ws_col: 0,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let fd = io::stdout().as_raw_fd();
        let ok = unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) } == 0;

        let cols = if ok && ws.ws_col > 0 { ws.ws_col } else { 80 };
        let rows = if ok && ws.ws_row > 0 { ws.ws_row } else { 24 };
        let width_px = if ok && ws.ws_xpixel > 0 {
            ws.ws_xpixel as u32
        } else {
            cols as u32 * 10
        };
        let height_px = if ok && ws.ws_ypixel > 0 {
            ws.ws_ypixel as u32
        } else {
            rows as u32 * 20
        };

        let cell_w = (width_px / cols.max(1) as u32).max(1);
        let cell_h = (height_px / rows.max(1) as u32).max(1);

        Self {
            cols,
            rows,
            width_px,
            height_px,
            cell_w,
            cell_h,
        }
    }
}

pub fn probe_kitty_graphics(timeout: Duration) -> bool {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return false;
    }

    let was_raw = crossterm::terminal::is_raw_mode_enabled().unwrap_or(false);
    if !was_raw && enable_raw_mode().is_err() {
        return false;
    }

    let mut stdout = io::stdout();
    let sent = stdout
        .write_all(b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\")
        .and_then(|_| stdout.flush())
        .is_ok();

    let supported = if sent {
        let raw = read_tty_until(timeout, |buf| {
            let s = String::from_utf8_lossy(buf);
            s.contains("\x1b_Gi=31;") && s.contains("\x1b\\")
        });
        let s = String::from_utf8_lossy(&raw);
        s.contains("\x1b_Gi=31;OK")
    } else {
        false
    };

    if !was_raw {
        let _ = disable_raw_mode();
    }

    supported
}

pub fn clear_all_images(out: &mut impl Write) -> Result<()> {
    out.write_all(b"\x1b_Ga=d,d=A,q=2\x1b\\")?;
    Ok(())
}

pub fn delete_image(out: &mut impl Write, id: u32) -> Result<()> {
    write!(out, "\x1b_Ga=d,d=I,i={id},q=2\x1b\\")?;
    Ok(())
}

pub fn present_rgba_direct(
    out: &mut impl Write,
    id: u32,
    rgba: &[u8],
    width: u32,
    height: u32,
    col: u16,
    row: u16,
    cols_span: u16,
    rows_span: u16,
) -> Result<()> {
    let pixel_count = (width as usize) * (height as usize);
    let mut rgb = Vec::with_capacity(pixel_count * 3);
    for px in rgba.chunks_exact(4) {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&rgb)?;
    let compressed = encoder.finish()?;
    let encoded = STANDARD.encode(&compressed);
    let chunks: Vec<&[u8]> = encoded.as_bytes().chunks(4096).collect();

    write!(out, "\x1b[{};{}H", row + 1, col + 1)?;
    for (idx, chunk) in chunks.iter().enumerate() {
        let more = if idx + 1 < chunks.len() { 1 } else { 0 };
        let payload = std::str::from_utf8(chunk)?;
        if idx == 0 {
            write!(
                out,
                "\x1b_Ga=T,f=24,o=z,t=d,i={id},s={width},v={height},c={cols_span},r={rows_span},C=1,m={more},q=2;{payload}\x1b\\"
            )?;
        } else {
            write!(out, "\x1b_Gm={more};{payload}\x1b\\")?;
        }
    }
    Ok(())
}
