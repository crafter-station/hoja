use crate::theme::Rgb;

pub const HINT_ALPHABET: [char; 9] = ['a', 's', 'd', 'f', 'g', 'h', 'j', 'k', 'l'];
pub const MAX_HINTS: usize = 81;

const GLYPH_W: u32 = 5;
const GLYPH_H: u32 = 7;
const GLYPH_ADVANCE: u32 = 6;

pub fn hint_labels(n: usize) -> Vec<String> {
    if n == 0 {
        return Vec::new();
    }
    if n <= HINT_ALPHABET.len() {
        return HINT_ALPHABET[..n].iter().map(|c| c.to_string()).collect();
    }
    let want = n.min(MAX_HINTS);
    let mut out = Vec::with_capacity(want);
    'outer: for first in HINT_ALPHABET {
        for second in HINT_ALPHABET {
            if out.len() >= want {
                break 'outer;
            }
            out.push(format!("{first}{second}"));
        }
    }
    out
}

#[derive(Debug, PartialEq, Eq)]
pub enum HintInput {
    Pending,
    Matched { index: usize, background: bool },
    NoMatch,
}

pub fn feed_hint_key(typed: &mut String, labels: &[String], ch: char) -> HintInput {
    if !ch.is_ascii_alphabetic() {
        return HintInput::NoMatch;
    }

    let mut candidate = typed.to_ascii_lowercase();
    candidate.push(ch.to_ascii_lowercase());

    let mut exact = None;
    let mut prefix = false;
    for (index, label) in labels.iter().enumerate() {
        if starts_with_ignore_ascii_case(label, &candidate) {
            if label.len() == candidate.len() {
                exact = Some(index);
                break;
            }
            prefix = true;
        }
    }

    if let Some(index) = exact {
        typed.push(ch);
        let background = typed.chars().any(|c| c.is_ascii_uppercase());
        return HintInput::Matched { index, background };
    }

    if prefix {
        typed.push(ch);
        return HintInput::Pending;
    }

    HintInput::NoMatch
}

fn starts_with_ignore_ascii_case(label: &str, prefix: &str) -> bool {
    if label.len() < prefix.len() || !label.is_char_boundary(prefix.len()) {
        return false;
    }
    label[..prefix.len()].eq_ignore_ascii_case(prefix)
}

pub fn glyph(ch: char) -> Option<[u8; 7]> {
    let rows = match ch.to_ascii_uppercase() {
        'A' => [0x0e, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        'B' => [0x1e, 0x11, 0x11, 0x1e, 0x11, 0x11, 0x1e],
        'C' => [0x0e, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0e],
        'D' => [0x1e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1e],
        'E' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x1f],
        'F' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x10],
        'G' => [0x0e, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0f],
        'H' => [0x11, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        'I' => [0x0e, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0e],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0c],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1f],
        'M' => [0x11, 0x1b, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x11, 0x19, 0x15, 0x13, 0x11, 0x11],
        'O' => [0x0e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        'P' => [0x1e, 0x11, 0x11, 0x1e, 0x10, 0x10, 0x10],
        'Q' => [0x0e, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0d],
        'R' => [0x1e, 0x11, 0x11, 0x1e, 0x14, 0x12, 0x11],
        'S' => [0x0f, 0x10, 0x10, 0x0e, 0x01, 0x01, 0x1e],
        'T' => [0x1f, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0a, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1b, 0x11],
        'X' => [0x11, 0x11, 0x0a, 0x04, 0x0a, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0a, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1f],
        '0' => [0x0e, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0e],
        '1' => [0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x0e],
        '2' => [0x0e, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1f],
        '3' => [0x1f, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0e],
        '4' => [0x02, 0x06, 0x0a, 0x12, 0x1f, 0x02, 0x02],
        '5' => [0x1f, 0x10, 0x1e, 0x01, 0x01, 0x11, 0x0e],
        '6' => [0x06, 0x08, 0x10, 0x1e, 0x11, 0x11, 0x0e],
        '7' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e],
        '9' => [0x0e, 0x11, 0x11, 0x0f, 0x01, 0x02, 0x0c],
        '*' => [0x00, 0x04, 0x15, 0x0e, 0x15, 0x04, 0x00],
        '?' => [0x0e, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04],
        _ => return None,
    };
    Some(rows)
}

pub fn hint_scale(cell_h: u32) -> u32 {
    (cell_h / 10).clamp(1, 4)
}

pub fn label_px_size(label: &str, scale: u32) -> (u32, u32) {
    let scale = scale.max(1);
    let pad = 2 * scale;
    let chars = label.chars().count() as u32;
    let w = chars * GLYPH_ADVANCE * scale + 2 * pad;
    let h = GLYPH_H * scale + 2 * pad;
    (w, h)
}

pub struct HintPaint<'a> {
    pub x: i64,
    pub y: i64,
    pub label: &'a str,
    pub fill: Rgb,
    pub ink: Rgb,
    pub scale: u32,
    pub dim_prefix: usize,
}

pub fn paint_hint(buf: &mut [u8], buf_w: u32, buf_h: u32, hint: &HintPaint<'_>) {
    let scale = hint.scale.max(1);
    let (w, h) = label_px_size(hint.label, scale);
    if w == 0 || h == 0 || buf_w == 0 || buf_h == 0 {
        return;
    }

    let right = hint.x.saturating_add(w as i64);
    let bottom = hint.y.saturating_add(h as i64);

    let x0 = hint.x.max(0);
    let y0 = hint.y.max(0);
    let x1 = right.min(buf_w as i64);
    let y1 = bottom.min(buf_h as i64);

    if x0 < x1 && y0 < y1 {
        for py in y0..y1 {
            for px in x0..x1 {
                let edge = px == hint.x || py == hint.y || px == right - 1 || py == bottom - 1;
                let color = if edge { hint.ink } else { hint.fill };
                put_px(buf, buf_w, px, py, color);
            }
        }
    }

    let pad = (2 * scale) as i64;
    let glyph_origin_y = hint.y.saturating_add(pad);
    let mut glyph_x = hint.x.saturating_add(pad);

    for (index, ch) in hint.label.chars().enumerate() {
        let ink = if index < hint.dim_prefix {
            hint.fill.mix(hint.ink, 0.35)
        } else {
            hint.ink
        };
        if let Some(rows) = glyph(ch) {
            for (row_index, bits) in rows.iter().enumerate() {
                for col in 0..GLYPH_W {
                    if bits & (1 << (GLYPH_W - 1 - col)) == 0 {
                        continue;
                    }
                    let base_x = glyph_x + (col * scale) as i64;
                    let base_y = glyph_origin_y + (row_index as u32 * scale) as i64;
                    for dy in 0..scale as i64 {
                        for dx in 0..scale as i64 {
                            put_px(buf, buf_w, base_x + dx, base_y + dy, ink);
                        }
                    }
                }
            }
        }
        glyph_x = glyph_x.saturating_add((GLYPH_ADVANCE * scale) as i64);
    }
}

fn put_px(buf: &mut [u8], buf_w: u32, x: i64, y: i64, color: Rgb) {
    if buf_w == 0 || x < 0 || y < 0 || x >= buf_w as i64 {
        return;
    }
    let Some(base) = (y as usize).checked_mul(buf_w as usize) else {
        return;
    };
    let Some(pos) = base.checked_add(x as usize) else {
        return;
    };
    let Some(idx) = pos.checked_mul(4) else {
        return;
    };
    if buf.len() < 4 || idx > buf.len() - 4 {
        return;
    }
    buf[idx] = color.r;
    buf[idx + 1] = color.g;
    buf[idx + 2] = color.b;
    buf[idx + 3] = 255;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_prefix_free(labels: &[String]) -> bool {
        labels.iter().all(|label| {
            !labels
                .iter()
                .any(|other| other != label && other.starts_with(label.as_str()))
        })
    }

    #[test]
    fn hint_labels_cover_each_shape() {
        assert!(hint_labels(0).is_empty());

        let nine = hint_labels(9);
        assert_eq!(nine.len(), 9);
        assert_eq!(nine, vec!["a", "s", "d", "f", "g", "h", "j", "k", "l"]);

        let ten = hint_labels(10);
        assert_eq!(ten.len(), 10);
        assert!(ten.iter().all(|label| label.len() == 2));
        assert_eq!(ten[0], "aa");
        assert_eq!(ten[1], "as");
        assert!(is_prefix_free(&ten));

        let many = hint_labels(500);
        assert_eq!(many.len(), MAX_HINTS);
        assert_eq!(many.last().map(String::as_str), Some("ll"));
        assert!(is_prefix_free(&many));
        assert_eq!(hint_labels(2).len(), 2);
        assert_eq!(hint_labels(81).len(), 81);
    }

    #[test]
    fn feed_hint_key_matches_case_insensitively() {
        let labels = hint_labels(10);

        let mut typed = String::new();
        assert_eq!(feed_hint_key(&mut typed, &labels, 'a'), HintInput::Pending);
        assert_eq!(
            feed_hint_key(&mut typed, &labels, 's'),
            HintInput::Matched {
                index: 1,
                background: false
            }
        );
        assert_eq!(typed, "as");

        let mut typed = String::new();
        assert_eq!(feed_hint_key(&mut typed, &labels, 'A'), HintInput::Pending);
        assert_eq!(
            feed_hint_key(&mut typed, &labels, 'S'),
            HintInput::Matched {
                index: 1,
                background: true
            }
        );
        assert_eq!(typed, "AS");

        let mut typed = String::new();
        assert_eq!(feed_hint_key(&mut typed, &labels, 'a'), HintInput::Pending);
        assert_eq!(
            feed_hint_key(&mut typed, &labels, 'S'),
            HintInput::Matched {
                index: 1,
                background: true
            }
        );
        assert_eq!(typed, "aS");

        let mut typed = String::new();
        assert_eq!(feed_hint_key(&mut typed, &labels, 'A'), HintInput::Pending);
        assert_eq!(
            feed_hint_key(&mut typed, &labels, 's'),
            HintInput::Matched {
                index: 1,
                background: true
            }
        );
        assert_eq!(typed, "As");
    }

    #[test]
    fn feed_hint_key_rejects_invalid_input_without_mutating_typed() {
        let labels = hint_labels(9);

        let mut typed = String::new();
        assert_eq!(feed_hint_key(&mut typed, &labels, '1'), HintInput::NoMatch);
        assert_eq!(feed_hint_key(&mut typed, &labels, ' '), HintInput::NoMatch);
        assert_eq!(feed_hint_key(&mut typed, &labels, 'é'), HintInput::NoMatch);
        assert!(typed.is_empty());

        let mut typed = String::from("a");
        assert_eq!(feed_hint_key(&mut typed, &labels, 'a'), HintInput::NoMatch);
        assert_eq!(typed, "a");

        let mut typed = String::new();
        assert_eq!(feed_hint_key(&mut typed, &labels, 'z'), HintInput::NoMatch);
        assert!(typed.is_empty());
    }

    #[test]
    fn single_char_labels_match_immediately() {
        let labels = hint_labels(9);
        let mut typed = String::new();
        assert_eq!(
            feed_hint_key(&mut typed, &labels, 'l'),
            HintInput::Matched {
                index: 8,
                background: false
            }
        );
        assert_eq!(typed, "l");
    }

    #[test]
    fn paint_hint_clips_without_panicking() {
        let fill = Rgb::new(0x10, 0x20, 0x30);
        let ink = Rgb::new(0xf0, 0xf0, 0xf0);
        let hint = |x: i64, y: i64| HintPaint {
            x,
            y,
            label: "as",
            fill,
            ink,
            scale: 1,
            dim_prefix: 1,
        };

        let mut buf = vec![0u8; 40 * 20 * 4];
        paint_hint(&mut buf, 40, 20, &hint(2, 3));
        assert_eq!(buf[((3 * 40) + 2) * 4 + 3], 255);
        assert_eq!(&buf[((3 * 40) + 2) * 4..((3 * 40) + 2) * 4 + 3], &[0xf0; 3]);

        let mut negative = vec![0u8; 40 * 20 * 4];
        paint_hint(&mut negative, 40, 20, &hint(-6, -8));
        assert_eq!(negative[3], 255, "badge covering the origin must paint it");
        assert!(negative.chunks(4).all(|px| px[3] == 0 || px[3] == 255));

        let mut outside = vec![0u8; 40 * 20 * 4];
        paint_hint(&mut outside, 40, 20, &hint(1_000, 900));
        paint_hint(&mut outside, 40, 20, &hint(i64::MAX / 2, i64::MIN / 2));
        paint_hint(&mut outside, 40, 20, &hint(-1_000, -900));
        assert!(outside.iter().all(|b| *b == 0));

        let mut empty: Vec<u8> = Vec::new();
        paint_hint(&mut empty, 0, 0, &hint(0, 0));
        paint_hint(&mut empty, 40, 20, &hint(1, 1));

        let mut short = vec![0u8; 7];
        paint_hint(&mut short, 40, 20, &hint(0, 0));

        let mut tight = vec![0u8; 4 * 4 * 4];
        paint_hint(&mut tight, 4, 4, &hint(0, 0));
        assert_eq!(tight.len(), 4 * 4 * 4);
    }

    #[test]
    fn paint_hint_marks_dimmed_prefix() {
        let fill = Rgb::new(0, 0, 0);
        let ink = Rgb::new(255, 255, 255);
        let mut buf = vec![0u8; 32 * 24 * 4];
        let hint = HintPaint {
            x: 0,
            y: 0,
            label: "aa",
            fill,
            ink,
            scale: 1,
            dim_prefix: 1,
        };
        paint_hint(&mut buf, 32, 24, &hint);

        let has = |target: Rgb| {
            buf.chunks(4)
                .any(|px| px[0] == target.r && px[1] == target.g && px[2] == target.b)
        };
        let dim = fill.mix(ink, 0.35);
        assert!(has(ink), "second glyph should use full ink");
        assert!(has(dim), "first glyph should use dimmed ink");
    }

    #[test]
    fn every_glyph_exists_and_uses_five_bits() {
        for ch in ('A'..='Z').chain('0'..='9') {
            let rows = glyph(ch).unwrap_or_else(|| panic!("missing glyph for {ch}"));
            for row in rows {
                assert_eq!(row & !0x1f, 0, "glyph {ch} row {row:#04x} overflows 5 bits");
            }
        }
        for ch in ['*', '?'] {
            let rows = glyph(ch).unwrap_or_else(|| panic!("missing glyph for {ch}"));
            assert!(rows.iter().all(|row| row & !0x1f == 0));
        }
        assert!(glyph('@').is_none());
        assert_eq!(glyph('a'), glyph('A'));
    }

    #[test]
    fn scale_and_size_follow_cell_height() {
        assert_eq!(hint_scale(0), 1);
        assert_eq!(hint_scale(9), 1);
        assert_eq!(hint_scale(10), 1);
        assert_eq!(hint_scale(25), 2);
        assert_eq!(hint_scale(10_000), 4);

        assert_eq!(label_px_size("a", 1), (10, 11));
        assert_eq!(label_px_size("as", 1), (16, 11));
        assert_eq!(label_px_size("as", 2), (32, 22));
        assert_eq!(label_px_size("", 3), (12, 33));
    }
}
