use std::io::{self, IsTerminal, Read, Write};
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

use crossterm::terminal::{disable_raw_mode, enable_raw_mode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    pub fn mix(self, other: Rgb, t: f32) -> Rgb {
        let t = t.clamp(0.0, 1.0);
        let blend = |a: u8, b: u8| -> u8 {
            (a as f32 + (b as f32 - a as f32) * t)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Rgb::new(
            blend(self.r, other.r),
            blend(self.g, other.g),
            blend(self.b, other.b),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeSource {
    Osc,
    Fallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub bg: Rgb,
    pub fg: Rgb,
    pub source: ThemeSource,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            bg: Rgb::new(0x1e, 0x1e, 0x2e),
            fg: Rgb::new(0xcd, 0xd6, 0xf4),
            source: ThemeSource::Fallback,
        }
    }
}

pub fn probe_theme(timeout: Duration) -> Theme {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Theme::default();
    }

    let was_raw = crossterm::terminal::is_raw_mode_enabled().unwrap_or(false);
    if !was_raw && enable_raw_mode().is_err() {
        return Theme::default();
    }

    let result = query_osc_colors(timeout);

    if !was_raw {
        let _ = disable_raw_mode();
    }

    match result {
        (Some(bg), Some(fg)) => Theme {
            bg,
            fg,
            source: ThemeSource::Osc,
        },
        (Some(bg), None) => Theme {
            bg,
            fg: Theme::default().fg,
            source: ThemeSource::Osc,
        },
        (None, Some(fg)) => Theme {
            bg: Theme::default().bg,
            fg,
            source: ThemeSource::Osc,
        },
        (None, None) => Theme::default(),
    }
}

fn query_osc_colors(timeout: Duration) -> (Option<Rgb>, Option<Rgb>) {
    let mut stdout = io::stdout();
    if stdout
        .write_all(b"\x1b]11;?\x07\x1b]10;?\x07")
        .and_then(|_| stdout.flush())
        .is_err()
    {
        return (None, None);
    }

    let raw = read_tty_until(timeout, |buf| {
        parse_osc_color(buf, 11).is_some() && parse_osc_color(buf, 10).is_some()
    });

    (parse_osc_color(&raw, 11), parse_osc_color(&raw, 10))
}

pub fn read_tty_until(timeout: Duration, done: impl Fn(&[u8]) -> bool) -> Vec<u8> {
    let fd = io::stdin().as_raw_fd();
    let deadline = Instant::now() + timeout;
    let mut buf = Vec::with_capacity(256);
    let mut chunk = [0u8; 256];

    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let ms = remaining.as_millis().min(i32::MAX as u128) as i32;
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut pfd, 1, ms) };
        if ready <= 0 {
            break;
        }
        let n = io::stdin().read(&mut chunk).unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if done(&buf) {
            break;
        }
    }

    buf
}

fn parse_osc_color(buf: &[u8], code: u8) -> Option<Rgb> {
    let text = String::from_utf8_lossy(buf);
    let needle = format!("\x1b]{code};rgb:");
    let start = text.find(&needle)? + needle.len();
    let rest = &text[start..];
    let end = rest
        .find('\x07')
        .or_else(|| rest.find("\x1b\\"))
        .unwrap_or(rest.len());
    let payload = &rest[..end];
    let mut parts = payload.split('/');
    let r = parse_hex_channel(parts.next()?)?;
    let g = parse_hex_channel(parts.next()?)?;
    let b = parse_hex_channel(parts.next()?)?;
    Some(Rgb::new(r, g, b))
}

fn parse_hex_channel(s: &str) -> Option<u8> {
    let trimmed = s.trim();
    match trimmed.len() {
        1 => {
            let v = u8::from_str_radix(trimmed, 16).ok()?;
            Some(v * 17)
        }
        2 => u8::from_str_radix(trimmed, 16).ok(),
        3 => {
            let v = u16::from_str_radix(trimmed, 16).ok()?;
            Some(((v as u32 * 255) / 0x0fff) as u8)
        }
        4 => {
            let v = u16::from_str_radix(trimmed, 16).ok()?;
            Some(((v as u32 * 255) / 0xffff) as u8)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_16bit_osc_rgb_bel() {
        let resp = b"\x1b]11;rgb:1e1e/1e1e/2e2e\x07\x1b]10;rgb:cdcd/d6d6/f4f4\x07";
        assert_eq!(parse_osc_color(resp, 11), Some(Rgb::new(0x1e, 0x1e, 0x2e)));
        assert_eq!(parse_osc_color(resp, 10), Some(Rgb::new(0xcd, 0xd6, 0xf4)));
    }

    #[test]
    fn parses_st_terminated_osc_rgb() {
        let resp = b"\x1b]11;rgb:ffff/ffff/ffff\x1b\\\x1b]10;rgb:0000/0000/0000\x1b\\";
        assert_eq!(parse_osc_color(resp, 11), Some(Rgb::new(255, 255, 255)));
        assert_eq!(parse_osc_color(resp, 10), Some(Rgb::new(0, 0, 0)));
    }

    #[test]
    fn mixes_channels_and_clamps_t() {
        let a = Rgb::new(0, 0, 0);
        let b = Rgb::new(200, 100, 50);
        assert_eq!(a.mix(b, 0.0), a);
        assert_eq!(a.mix(b, 1.0), b);
        assert_eq!(a.mix(b, 0.5), Rgb::new(100, 50, 25));
        assert_eq!(a.mix(b, -1.0), a);
        assert_eq!(a.mix(b, 9.0), b);
        assert_eq!(Rgb::new(255, 255, 255).mix(a, 0.5), Rgb::new(128, 128, 128));
    }
}
