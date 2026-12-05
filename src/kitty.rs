use std::io::{self, IsTerminal, Write};
use std::os::fd::AsRawFd;
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::{Context, Result};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use flate2::Compression;
use flate2::write::ZlibEncoder;

use crate::theme::read_tty_until;

static TMUX_ACTIVE: OnceLock<bool> = OnceLock::new();

pub fn tmux_active() -> bool {
    *TMUX_ACTIVE.get_or_init(|| std::env::var_os("TMUX").is_some_and(|value| !value.is_empty()))
}

pub fn wrap_tmux_passthrough(apc: &str) -> String {
    let escaped = apc.bytes().filter(|byte| *byte == b'\x1b').count();
    let mut wrapped = String::with_capacity(apc.len() + escaped + 8);
    wrapped.push_str("\x1bPtmux;");
    for ch in apc.chars() {
        if ch == '\x1b' {
            wrapped.push('\x1b');
        }
        wrapped.push(ch);
    }
    wrapped.push_str("\x1b\\");
    wrapped
}

fn wrap_if_tmux(apc: String) -> String {
    if tmux_active() {
        wrap_tmux_passthrough(&apc)
    } else {
        apc
    }
}

fn emit_apc_mode(out: &mut impl Write, apc: &str, tmux: bool) -> io::Result<()> {
    if tmux {
        out.write_all(wrap_tmux_passthrough(apc).as_bytes())
    } else {
        out.write_all(apc.as_bytes())
    }
}

fn emit_apc(out: &mut impl Write, apc: &str) -> io::Result<()> {
    emit_apc_mode(out, apc, tmux_active())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalMetrics {
    pub cols: u16,
    pub rows: u16,
    pub width_px: u32,
    pub height_px: u32,
    pub cell_w: u32,
    pub cell_h: u32,
}

impl TerminalMetrics {
    fn query_raw() -> (Self, bool) {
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
        let has_px = ok && ws.ws_xpixel > 0 && ws.ws_ypixel > 0;
        let width_px = if has_px {
            ws.ws_xpixel as u32
        } else {
            cols as u32 * 10
        };
        let height_px = if has_px {
            ws.ws_ypixel as u32
        } else {
            rows as u32 * 20
        };

        let cell_w = (width_px / cols.max(1) as u32).max(1);
        let cell_h = (height_px / rows.max(1) as u32).max(1);

        (
            Self {
                cols,
                rows,
                width_px,
                height_px,
                cell_w,
                cell_h,
            },
            has_px,
        )
    }

    pub fn query() -> Self {
        Self::query_raw().0
    }

    /// Waits briefly for newly spawned multiplexer panes (which often boot at a
    /// placeholder 80x24 / 640x384 PTY before the GUI client sends its first
    /// resize) so frame 1 paints at the real pane size without a layout shift.
    pub fn settle_initial(max_wait: Duration) -> Self {
        let (initial, has_px) = Self::query_raw();
        let looks_placeholder = !has_px
            || (initial.cols == 80
                && initial.rows == 24
                && initial.cell_w == 8
                && initial.cell_h == 16);
        if !looks_placeholder || !io::stdout().is_terminal() {
            return initial;
        }
        let deadline = std::time::Instant::now() + max_wait;
        let mut latest = initial;
        while std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
            let (cur, cur_px) = Self::query_raw();
            if cur != initial || (cur_px && !has_px) {
                latest = cur;
                let settle_end = std::time::Instant::now() + Duration::from_millis(25);
                while std::time::Instant::now() < settle_end {
                    std::thread::sleep(Duration::from_millis(10));
                    latest = Self::query();
                }
                break;
            }
        }
        latest
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KittyTransport {
    Shm,
    TempFile,
    Direct,
}

impl KittyTransport {
    pub fn label(self) -> &'static str {
        match self {
            Self::Shm => "shm (t=s)",
            Self::TempFile => "temp-file (t=t)",
            Self::Direct => "direct (t=d)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Shm => "shm",
            Self::TempFile => "tmp",
            Self::Direct => "dir",
        }
    }
}

fn is_remote_session() -> bool {
    std::env::var_os("SSH_CONNECTION").is_some() || std::env::var_os("SSH_TTY").is_some()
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
    let sent = emit_apc(&mut stdout, "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\")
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

pub fn probe_kitty_transport(timeout: Duration) -> KittyTransport {
    if is_remote_session() || !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return KittyTransport::Direct;
    }

    let was_raw = crossterm::terminal::is_raw_mode_enabled().unwrap_or(false);
    if !was_raw && enable_raw_mode().is_err() {
        return KittyTransport::Direct;
    }

    let mut chosen = KittyTransport::Direct;
    // No reply (for example tmux swallowing passthrough answers) leaves the transport Direct.
    let mut got_kitty_reply = cfg!(not(unix));

    #[cfg(unix)]
    {
        let name = format!("/hoja-q-{:x}", std::process::id() & 0xfffff);
        if write_shm_bytes(&name, &[0, 0, 0, 255]).is_ok() {
            let payload = STANDARD.encode(name.as_bytes());
            let apc = format!("\x1b_Gi=32,s=1,v=1,S=4,a=q,t=s,f=32;{payload}\x1b\\");
            let mut stdout = io::stdout();
            let sent = emit_apc(&mut stdout, &apc)
                .and_then(|_| stdout.flush())
                .is_ok();
            let ok = if sent {
                let raw = read_tty_until(timeout, |buf| {
                    let s = String::from_utf8_lossy(buf);
                    s.contains("\x1b_Gi=32;") && s.contains("\x1b\\")
                });
                let text = String::from_utf8_lossy(&raw);
                got_kitty_reply = text.contains("\x1b_Gi=32;");
                text.contains("\x1b_Gi=32;OK")
            } else {
                false
            };
            // Always unlink after a probe (the terminal may or may not unlink on a=q).
            unlink_shm(&name);
            if ok {
                chosen = KittyTransport::Shm;
            }
        }
    }

    if chosen == KittyTransport::Direct && got_kitty_reply {
        let path = temp_graphics_path(0);
        if write_temp_graphics_file(&path, &[0, 0, 0, 255]).is_ok() {
            let payload = STANDARD.encode(path.to_string_lossy().as_bytes());
            let apc = format!("\x1b_Gi=33,s=1,v=1,S=4,a=q,t=t,f=32;{payload}\x1b\\");
            let mut stdout = io::stdout();
            let sent = emit_apc(&mut stdout, &apc)
                .and_then(|_| stdout.flush())
                .is_ok();
            let ok = if sent {
                let raw = read_tty_until(timeout, |buf| {
                    let s = String::from_utf8_lossy(buf);
                    s.contains("\x1b_Gi=33;") && s.contains("\x1b\\")
                });
                String::from_utf8_lossy(&raw).contains("\x1b_Gi=33;OK")
            } else {
                false
            };
            let _ = std::fs::remove_file(&path);
            if ok {
                chosen = KittyTransport::TempFile;
            }
        }
    }

    if !was_raw {
        let _ = disable_raw_mode();
    }

    chosen
}

pub fn clear_all_images(out: &mut impl Write) -> Result<()> {
    emit_apc(out, "\x1b_Ga=d,d=A,q=2\x1b\\")?;
    Ok(())
}

pub fn delete_image(out: &mut impl Write, id: u32) -> Result<()> {
    emit_apc(out, &format!("\x1b_Ga=d,d=I,i={id},q=2\x1b\\"))?;
    Ok(())
}

fn shm_frame_name(pid: u32, seq: u64) -> String {
    // macOS PSHMNAMLEN is 31 bytes including NUL; this stays <= 24 bytes.
    format!("/hoja-{:x}-{:x}", pid & 0xfffff, seq & 0xffff_ffff)
}

fn temp_graphics_path(seq: u64) -> std::path::PathBuf {
    // Kitty/Ghostty/Rex require "tty-graphics-protocol" in t=t paths.
    std::env::temp_dir().join(format!(
        "hoja-tty-graphics-protocol-{}-{seq}.rgba",
        std::process::id()
    ))
}

fn write_temp_graphics_file(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    use std::fs::OpenOptions;
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts
        .open(path)
        .with_context(|| format!("failed to create temp graphics file {}", path.display()))?;
    if let Err(err) = file.write_all(bytes) {
        let _ = std::fs::remove_file(path);
        return Err(err.into());
    }
    Ok(())
}

#[cfg(unix)]
fn write_shm_bytes(name: &str, bytes: &[u8]) -> Result<()> {
    use std::ffi::CString;
    if bytes.is_empty() {
        return Ok(());
    }
    let cname = CString::new(name).context("invalid shm name")?;
    unsafe {
        let fd = libc::shm_open(
            cname.as_ptr(),
            libc::O_CREAT | libc::O_EXCL | libc::O_RDWR,
            0o600 as libc::c_uint,
        );
        if fd < 0 {
            return Err(io::Error::last_os_error()).context("shm_open failed");
        }
        if libc::ftruncate(fd, bytes.len() as libc::off_t) != 0 {
            let err = io::Error::last_os_error();
            libc::close(fd);
            libc::shm_unlink(cname.as_ptr());
            return Err(err).context("ftruncate on shm failed");
        }
        let ptr = libc::mmap(
            std::ptr::null_mut(),
            bytes.len(),
            libc::PROT_WRITE,
            libc::MAP_SHARED,
            fd,
            0,
        );
        if ptr == libc::MAP_FAILED {
            let err = io::Error::last_os_error();
            libc::close(fd);
            libc::shm_unlink(cname.as_ptr());
            return Err(err).context("mmap on shm failed");
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
        libc::munmap(ptr, bytes.len());
        libc::close(fd);
    }
    Ok(())
}

#[cfg(unix)]
fn unlink_shm(name: &str) {
    if let Ok(cname) = std::ffi::CString::new(name) {
        unsafe {
            libc::shm_unlink(cname.as_ptr());
        }
    }
}

enum PreparedCleanup {
    #[cfg(unix)]
    Shm(String),
    TempFile(std::path::PathBuf),
}

pub struct PreparedTransmit {
    escape: String,
    cleanup: Option<PreparedCleanup>,
}

impl PreparedTransmit {
    pub fn emit(mut self, out: &mut impl Write) -> Result<()> {
        out.write_all(self.escape.as_bytes())?;
        // Ownership transfers to the terminal once the escape is written.
        self.cleanup = None;
        Ok(())
    }
}

impl Drop for PreparedTransmit {
    fn drop(&mut self) {
        if let Some(cleanup) = self.cleanup.take() {
            match cleanup {
                #[cfg(unix)]
                PreparedCleanup::Shm(name) => unlink_shm(&name),
                PreparedCleanup::TempFile(path) => {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
    }
}

pub fn prepare_transmit_rgba(
    transport: KittyTransport,
    id: u32,
    seq: u64,
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<PreparedTransmit> {
    if width == 0 || height == 0 || rgba.is_empty() {
        return Ok(PreparedTransmit {
            escape: String::new(),
            cleanup: None,
        });
    }
    let byte_len = rgba.len();

    #[cfg(unix)]
    if transport == KittyTransport::Shm {
        let name = shm_frame_name(std::process::id(), seq);
        if write_shm_bytes(&name, rgba).is_ok() {
            let payload = STANDARD.encode(name.as_bytes());
            let escape = wrap_if_tmux(format!(
                "\x1b_Ga=t,f=32,t=s,i={id},s={width},v={height},S={byte_len},q=2;{payload}\x1b\\"
            ));
            return Ok(PreparedTransmit {
                escape,
                cleanup: Some(PreparedCleanup::Shm(name)),
            });
        }
    }

    if transport == KittyTransport::TempFile {
        let path = temp_graphics_path(seq);
        if write_temp_graphics_file(&path, rgba).is_ok() {
            let payload = STANDARD.encode(path.to_string_lossy().as_bytes());
            let escape = wrap_if_tmux(format!(
                "\x1b_Ga=t,f=32,t=t,i={id},s={width},v={height},S={byte_len},q=2;{payload}\x1b\\"
            ));
            return Ok(PreparedTransmit {
                escape,
                cleanup: Some(PreparedCleanup::TempFile(path)),
            });
        }
    }

    let mut scratch = Vec::new();
    let mut direct_buf = Vec::new();
    transmit_rgba_direct_with_scratch(&mut scratch, &mut direct_buf, id, rgba, width, height)?;
    Ok(PreparedTransmit {
        escape: String::from_utf8(direct_buf)?,
        cleanup: None,
    })
}

pub struct KittyPresenter {
    transport: KittyTransport,
    seq: u64,
    rgb_scratch: Vec<u8>,
}

impl KittyPresenter {
    pub fn new(transport: KittyTransport) -> Self {
        Self {
            transport,
            seq: 1,
            rgb_scratch: Vec::new(),
        }
    }

    pub fn transport(&self) -> KittyTransport {
        self.transport
    }

    pub fn alloc_seq(&mut self) -> u64 {
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1).max(1);
        seq
    }

    pub fn transmit_rgba(
        &mut self,
        out: &mut impl Write,
        id: u32,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> Result<()> {
        if width == 0 || height == 0 || rgba.is_empty() {
            return Ok(());
        }
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1).max(1);
        let byte_len = rgba.len();

        #[cfg(unix)]
        if self.transport == KittyTransport::Shm {
            let name = shm_frame_name(std::process::id(), seq);
            if write_shm_bytes(&name, rgba).is_ok() {
                let payload = STANDARD.encode(name.as_bytes());
                let apc = format!(
                    "\x1b_Ga=t,f=32,t=s,i={id},s={width},v={height},S={byte_len},q=2;{payload}\x1b\\"
                );
                let res = emit_apc(out, &apc);
                if res.is_err() {
                    unlink_shm(&name);
                }
                return res.map_err(Into::into);
            }
        }

        if self.transport == KittyTransport::TempFile {
            let path = temp_graphics_path(seq);
            if write_temp_graphics_file(&path, rgba).is_ok() {
                let payload = STANDARD.encode(path.to_string_lossy().as_bytes());
                let apc = format!(
                    "\x1b_Ga=t,f=32,t=t,i={id},s={width},v={height},S={byte_len},q=2;{payload}\x1b\\"
                );
                let res = emit_apc(out, &apc);
                if res.is_err() {
                    let _ = std::fs::remove_file(&path);
                }
                return res.map_err(Into::into);
            }
        }

        transmit_rgba_direct_with_scratch(&mut self.rgb_scratch, out, id, rgba, width, height)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn place_crop(
        out: &mut impl Write,
        id: u32,
        placement_id: u32,
        src_x: u32,
        src_y: u32,
        src_w: u32,
        src_h: u32,
        col: u16,
        row: u16,
        cols_span: u16,
        rows_span: u16,
    ) -> Result<()> {
        place_crop_mode(
            out,
            id,
            placement_id,
            src_x,
            src_y,
            src_w,
            src_h,
            col,
            row,
            cols_span,
            rows_span,
            tmux_active(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    #[allow(dead_code)]
    pub fn present_rgba(
        &mut self,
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
        if width == 0 || height == 0 || rgba.is_empty() {
            return Ok(());
        }
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1).max(1);
        let byte_len = rgba.len();

        #[cfg(unix)]
        if self.transport == KittyTransport::Shm {
            let name = shm_frame_name(std::process::id(), seq);
            if write_shm_bytes(&name, rgba).is_ok() {
                let payload = STANDARD.encode(name.as_bytes());
                let apc = format!(
                    "\x1b_Ga=T,f=32,t=s,i={id},s={width},v={height},S={byte_len},c={cols_span},r={rows_span},C=1,q=2;{payload}\x1b\\"
                );
                let pos = write!(out, "\x1b[{};{}H", row + 1, col + 1);
                let res = pos.and_then(|_| emit_apc(out, &apc));
                if res.is_err() {
                    unlink_shm(&name);
                }
                return res.map_err(Into::into);
            }
        }

        if self.transport == KittyTransport::TempFile {
            let path = temp_graphics_path(seq);
            if write_temp_graphics_file(&path, rgba).is_ok() {
                let payload = STANDARD.encode(path.to_string_lossy().as_bytes());
                let apc = format!(
                    "\x1b_Ga=T,f=32,t=t,i={id},s={width},v={height},S={byte_len},c={cols_span},r={rows_span},C=1,q=2;{payload}\x1b\\"
                );
                let pos = write!(out, "\x1b[{};{}H", row + 1, col + 1);
                let res = pos.and_then(|_| emit_apc(out, &apc));
                if res.is_err() {
                    let _ = std::fs::remove_file(&path);
                }
                return res.map_err(Into::into);
            }
        }

        present_rgba_direct_with_scratch(
            &mut self.rgb_scratch,
            out,
            id,
            rgba,
            width,
            height,
            col,
            row,
            cols_span,
            rows_span,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn place_crop_mode(
    out: &mut impl Write,
    id: u32,
    placement_id: u32,
    src_x: u32,
    src_y: u32,
    src_w: u32,
    src_h: u32,
    col: u16,
    row: u16,
    cols_span: u16,
    rows_span: u16,
    tmux: bool,
) -> Result<()> {
    write!(out, "\x1b[{};{}H", row + 1, col + 1)?;
    let apc = format!(
        "\x1b_Ga=p,i={id},p={placement_id},x={src_x},y={src_y},w={src_w},h={src_h},c={cols_span},r={rows_span},C=1,q=2\x1b\\"
    );
    emit_apc_mode(out, &apc, tmux)?;
    Ok(())
}

fn transmit_rgba_direct_with_scratch(
    rgb: &mut Vec<u8>,
    out: &mut impl Write,
    id: u32,
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<()> {
    let pixel_count = (width as usize) * (height as usize);
    rgb.clear();
    rgb.reserve(pixel_count * 3);
    for px in rgba.as_chunks::<4>().0 {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(rgb)?;
    let compressed = encoder.finish()?;
    let encoded = STANDARD.encode(&compressed);
    let chunks: Vec<&[u8]> = encoded.as_bytes().chunks(4096).collect();

    for (idx, chunk) in chunks.iter().enumerate() {
        let more = if idx + 1 < chunks.len() { 1 } else { 0 };
        let payload = std::str::from_utf8(chunk)?;
        let apc = if idx == 0 {
            format!(
                "\x1b_Ga=t,f=24,o=z,t=d,i={id},s={width},v={height},m={more},q=2;{payload}\x1b\\"
            )
        } else {
            format!("\x1b_Gm={more};{payload}\x1b\\")
        };
        emit_apc(out, &apc)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn present_rgba_direct_with_scratch(
    rgb: &mut Vec<u8>,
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
    rgb.clear();
    rgb.reserve(pixel_count * 3);
    for px in rgba.as_chunks::<4>().0 {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(rgb)?;
    let compressed = encoder.finish()?;
    let encoded = STANDARD.encode(&compressed);
    let chunks: Vec<&[u8]> = encoded.as_bytes().chunks(4096).collect();

    write!(out, "\x1b[{};{}H", row + 1, col + 1)?;
    for (idx, chunk) in chunks.iter().enumerate() {
        let more = if idx + 1 < chunks.len() { 1 } else { 0 };
        let payload = std::str::from_utf8(chunk)?;
        let apc = if idx == 0 {
            format!(
                "\x1b_Ga=T,f=24,o=z,t=d,i={id},s={width},v={height},c={cols_span},r={rows_span},C=1,m={more},q=2;{payload}\x1b\\"
            )
        } else {
            format!("\x1b_Gm={more};{payload}\x1b\\")
        };
        emit_apc(out, &apc)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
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
    let mut scratch = Vec::new();
    present_rgba_direct_with_scratch(
        &mut scratch,
        out,
        id,
        rgba,
        width,
        height,
        col,
        row,
        cols_span,
        rows_span,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shm_name_fits_macos_limit() {
        let name = shm_frame_name(u32::MAX, u64::MAX);
        assert!(name.starts_with('/'));
        assert!(!name[1..].contains('/'));
        assert!(name.len() <= 30, "name too long for macOS shm: {name}");
    }

    #[cfg(unix)]
    #[test]
    fn shm_write_and_read_back_roundtrip() {
        let name = shm_frame_name(std::process::id(), 9_999_001);
        unlink_shm(&name);
        let payload = vec![10u8, 20, 30, 255, 40, 50, 60, 255];
        write_shm_bytes(&name, &payload).expect("write shm");

        let cname = std::ffi::CString::new(name.as_str()).unwrap();
        let read_back = unsafe {
            let fd = libc::shm_open(cname.as_ptr(), libc::O_RDONLY, 0);
            assert!(fd >= 0, "shm_open read failed");
            let ptr = libc::mmap(
                std::ptr::null_mut(),
                payload.len(),
                libc::PROT_READ,
                libc::MAP_SHARED,
                fd,
                0,
            );
            assert_ne!(ptr, libc::MAP_FAILED);
            let slice = std::slice::from_raw_parts(ptr as *const u8, payload.len()).to_vec();
            libc::munmap(ptr, payload.len());
            libc::close(fd);
            slice
        };
        unlink_shm(&name);
        assert_eq!(read_back, payload);
    }

    #[test]
    fn temp_file_present_emits_single_escape_with_required_token() {
        let mut presenter = KittyPresenter::new(KittyTransport::TempFile);
        let mut out = Vec::new();
        let rgba = vec![1u8, 2, 3, 255, 4, 5, 6, 255];
        presenter
            .present_rgba(&mut out, 7, &rgba, 2, 1, 0, 0, 2, 1)
            .expect("present temp file");
        let text = String::from_utf8(out).expect("utf8");
        assert!(text.contains("a=T,f=32,t=t,i=7,s=2,v=1"));
        let b64 = text
            .rsplit(';')
            .next()
            .and_then(|rest| rest.strip_suffix("\x1b\\"))
            .expect("payload");
        let decoded = String::from_utf8(STANDARD.decode(b64).expect("decode")).expect("path utf8");
        assert!(decoded.contains("tty-graphics-protocol"));
        let disk = std::fs::read(&decoded).expect("read temp graphics file");
        assert_eq!(disk, rgba);
        let _ = std::fs::remove_file(&decoded);
    }

    #[test]
    fn direct_present_reuses_scratch_and_emits_zlib_rgb() {
        let mut presenter = KittyPresenter::new(KittyTransport::Direct);
        let rgba = [12u8, 34, 56, 255].repeat(16);
        let mut out = Vec::new();
        presenter
            .present_rgba(&mut out, 3, &rgba, 4, 4, 2, 1, 4, 4)
            .expect("present direct");
        let text = String::from_utf8(out).expect("utf8");
        assert!(text.starts_with("\x1b[2;3H\x1b_Ga=T,f=24,o=z,t=d,i=3,s=4,v=4"));
        assert!(presenter.rgb_scratch.capacity() >= 48);
    }

    #[test]
    fn place_crop_emits_single_70_byte_gpu_scroll_escape() {
        let mut out = Vec::new();
        KittyPresenter::place_crop(&mut out, 42, 1, 0, 320, 2400, 1440, 28, 0, 92, 35)
            .expect("place_crop");
        let text = String::from_utf8(out).expect("utf8");
        assert_eq!(
            text,
            "\x1b[1;29H\x1b_Ga=p,i=42,p=1,x=0,y=320,w=2400,h=1440,c=92,r=35,C=1,q=2\x1b\\"
        );
    }

    #[test]
    fn wrap_tmux_passthrough_matches_golden_bytes() {
        assert_eq!(
            wrap_tmux_passthrough("\x1b_Ga=d,d=A\x1b\\"),
            "\x1bPtmux;\x1b\x1b_Ga=d,d=A\x1b\x1b\\\x1b\\"
        );
    }

    #[test]
    fn wrap_tmux_passthrough_doubles_inner_escapes_only() {
        let apc = "\x1b_Ga=d,d=A\x1b\\";
        let wrapped = wrap_tmux_passthrough(apc);
        let body = wrapped
            .strip_prefix("\x1bPtmux;")
            .and_then(|rest| rest.strip_suffix("\x1b\\"))
            .expect("balanced dcs wrapper");
        let input_escapes = apc.matches('\x1b').count();
        assert_eq!(body.matches('\x1b').count(), input_escapes * 2);
        assert_eq!(wrapped.matches('\x1b').count(), input_escapes * 2 + 2);
        assert_eq!(wrapped.matches("\x1bPtmux;").count(), 1);
        let mut chars = body.chars();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' {
                assert_eq!(chars.next(), Some('\x1b'), "lone ESC inside dcs body");
            }
        }
    }

    #[test]
    fn emit_apc_mode_is_byte_identical_raw_and_wrapped_in_tmux() {
        let apc = "\x1b_Ga=d,d=A,q=2\x1b\\";

        let mut raw = Vec::new();
        emit_apc_mode(&mut raw, apc, false).expect("raw emit");
        assert_eq!(raw, apc.as_bytes());

        let mut wrapped = Vec::new();
        emit_apc_mode(&mut wrapped, apc, true).expect("tmux emit");
        let text = String::from_utf8(wrapped).expect("utf8");
        assert_eq!(text, wrap_tmux_passthrough(apc));
        assert!(text.starts_with("\x1bPtmux;"));
        assert!(text.ends_with("\x1b\\"));
        assert_eq!(text.matches('\x1b').count(), 6);
    }

    #[test]
    fn clear_and_delete_image_emit_raw_apc_without_tmux() {
        let mut out = Vec::new();
        clear_all_images(&mut out).expect("clear");
        delete_image(&mut out, 5).expect("delete");
        let text = String::from_utf8(out).expect("utf8");
        assert_eq!(text, "\x1b_Ga=d,d=A,q=2\x1b\\\x1b_Ga=d,d=I,i=5,q=2\x1b\\");
    }

    #[test]
    fn place_crop_under_tmux_keeps_cup_raw_before_dcs() {
        let mut out = Vec::new();
        place_crop_mode(&mut out, 42, 1, 0, 320, 2400, 1440, 28, 0, 92, 35, true)
            .expect("place_crop");
        let text = String::from_utf8(out).expect("utf8");
        let apc = "\x1b_Ga=p,i=42,p=1,x=0,y=320,w=2400,h=1440,c=92,r=35,C=1,q=2\x1b\\";
        assert!(text.starts_with("\x1b[1;29H\x1bPtmux;\x1b\x1b_Ga=p,i=42"));
        assert_eq!(text, format!("\x1b[1;29H{}", wrap_tmux_passthrough(apc)));
        assert_eq!(text.matches("\x1bPtmux;").count(), 1);
        assert_eq!(text.matches("\x1b[1;29H").count(), 1);
    }

    #[test]
    fn prepared_transmit_drops_unemitted_temp_file() {
        let rgba = [1u8, 2, 3, 255].repeat(4);
        let prepared =
            prepare_transmit_rgba(KittyTransport::TempFile, 99, 777_001, &rgba, 2, 2).unwrap();
        let path = match &prepared.cleanup {
            Some(PreparedCleanup::TempFile(p)) => p.clone(),
            _ => panic!("expected temp file cleanup"),
        };
        assert!(path.is_file());
        drop(prepared);
        assert!(
            !path.exists(),
            "dropping stale PreparedTransmit must unlink temp file"
        );
    }
}
