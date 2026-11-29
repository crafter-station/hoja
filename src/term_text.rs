const ELLIPSIS: char = '…';

pub fn sanitize(s: &str, max_chars: usize) -> String {
    let stripped = strip_ansi(s);
    let mut out = String::with_capacity(stripped.len().min(max_chars.saturating_mul(4) + 8));
    for ch in stripped.chars() {
        if is_bidi_control(ch) {
            continue;
        }
        let ch = if ch.is_control() { ' ' } else { ch };
        if ch.is_whitespace() {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
            continue;
        }
        out.push(ch);
    }
    truncate_with_ellipsis(out.trim_end(), max_chars)
}

pub fn fit_cols(s: &str, cols: usize) -> String {
    if cols == 0 {
        return String::new();
    }
    if display_width(s) <= cols {
        return s.to_string();
    }
    let budget = cols.saturating_sub(1);
    let mut out = String::new();
    let mut used = 0usize;
    for ch in s.chars() {
        let width = char_display_width(ch);
        if used + width > budget {
            break;
        }
        out.push(ch);
        used += width;
    }
    out.push(ELLIPSIS);
    out
}

pub fn display_width(s: &str) -> usize {
    s.chars().map(char_display_width).sum()
}

pub fn char_display_width(ch: char) -> usize {
    let cp = ch as u32;
    if cp < 0x20 || (0x7f..=0x9f).contains(&cp) {
        return 0;
    }
    if is_zero_width(cp) {
        return 0;
    }
    if is_wide(cp) { 2 } else { 1 }
}

fn is_zero_width(cp: u32) -> bool {
    matches!(
        cp,
        0x0300..=0x036f
            | 0x0483..=0x0489
            | 0x0591..=0x05bd
            | 0x0610..=0x061a
            | 0x064b..=0x065f
            | 0x0670
            | 0x06d6..=0x06dc
            | 0x0e31
            | 0x0e34..=0x0e3a
            | 0x0e47..=0x0e4e
            | 0x1ab0..=0x1aff
            | 0x1dc0..=0x1dff
            | 0x200b..=0x200f
            | 0x2028..=0x202e
            | 0x2060..=0x2064
            | 0x20d0..=0x20ff
            | 0xfe00..=0xfe0f
            | 0xfe20..=0xfe2f
            | 0xfeff
            | 0xe0100..=0xe01ef
    )
}

fn is_wide(cp: u32) -> bool {
    matches!(
        cp,
        0x1100..=0x115f
            | 0x2e80..=0x303e
            | 0x3041..=0x33ff
            | 0x3400..=0x4dbf
            | 0x4e00..=0x9fff
            | 0xa000..=0xa4cf
            | 0xa960..=0xa97f
            | 0xac00..=0xd7a3
            | 0xf900..=0xfaff
            | 0xfe10..=0xfe19
            | 0xfe30..=0xfe6f
            | 0xff00..=0xff60
            | 0xffe0..=0xffe6
            | 0x1b000..=0x1b001
            | 0x1f004
            | 0x1f0cf
            | 0x1f18e
            | 0x1f191..=0x1f19a
            | 0x1f200..=0x1f320
            | 0x1f32d..=0x1f9ff
            | 0x1fa70..=0x1faff
            | 0x20000..=0x3fffd
    )
}

pub fn sanitize_multiline(s: &str) -> String {
    let stripped = strip_ansi(s);
    let mut out = String::with_capacity(stripped.len());
    for ch in stripped.chars() {
        if is_bidi_control(ch) || ch == '\r' {
            continue;
        }
        let ch = if ch == '\n' || ch == '\t' {
            ch
        } else if ch.is_control() {
            ' '
        } else {
            ch
        };
        out.push(ch);
    }
    out
}

fn truncate_with_ellipsis(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        return s.to_string();
    }
    chars.truncate(max_chars);
    if let Some(last) = chars.last_mut() {
        *last = ELLIPSIS;
    }
    chars.into_iter().collect()
}

fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{200e}'
            | '\u{200f}'
            | '\u{061c}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
    )
}

fn strip_ansi(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != 0x1b {
            let start = i;
            while i < bytes.len() && bytes[i] != 0x1b {
                i += 1;
            }
            out.push_str(std::str::from_utf8(&bytes[start..i]).unwrap_or_default());
            continue;
        }
        match bytes.get(i + 1) {
            Some(b'[') => {
                let mut j = i + 2;
                while j < bytes.len() && !(0x40..=0x7e).contains(&bytes[j]) {
                    j += 1;
                }
                if j >= bytes.len() {
                    return out;
                }
                i = j + 1;
            }
            Some(b']') => {
                let mut j = i + 2;
                loop {
                    if j >= bytes.len() {
                        return out;
                    }
                    if bytes[j] == 0x07 {
                        j += 1;
                        break;
                    }
                    if bytes[j] == 0x1b && bytes.get(j + 1) == Some(&b'\\') {
                        j += 2;
                        break;
                    }
                    j += 1;
                }
                i = j;
            }
            Some(_) => i += 2,
            None => i += 1,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_esc_csi_osc_c1_and_bidi() {
        let input =
            "\x1b[31mRed\x1b[0m \x1b]52;c;aGVsbG8=\x07text\u{009b}1m\u{202e}evil\u{202c}\u{200f}";
        assert_eq!(sanitize(input, 80), "Red text 1mevil");
        assert_eq!(sanitize("\x1b]0;title\x1b\\after", 80), "after");
        assert_eq!(sanitize("a\t\t b\r\nc", 80), "a b c");
    }

    #[test]
    fn truncates_by_chars_with_ellipsis() {
        assert_eq!(sanitize("hello world", 5), "hell…");
        assert_eq!(sanitize("hello", 5), "hello");
        assert_eq!(sanitize("hello", 0), "");
        assert_eq!(fit_cols("abcdef", 4), "abc…");
        assert_eq!(fit_cols("abc", 4), "abc");
        assert_eq!(fit_cols("abcdef", 0), "");
        assert_eq!(fit_cols("abc", 2), "a…");
    }

    #[test]
    fn display_width_counts_wide_and_zero_width_cells() {
        assert_eq!(char_display_width('a'), 1);
        assert_eq!(char_display_width('·'), 1);
        assert_eq!(char_display_width('日'), 2);
        assert_eq!(char_display_width('한'), 2);
        assert_eq!(char_display_width('ｱ'), 1);
        assert_eq!(char_display_width('ア'), 2);
        assert_eq!(char_display_width('\u{ff21}'), 2);
        assert_eq!(char_display_width('\u{1f4c4}'), 2);
        assert_eq!(char_display_width('\u{0301}'), 0);
        assert_eq!(char_display_width('\u{200b}'), 0);
        assert_eq!(char_display_width('\u{fe0f}'), 0);
        assert_eq!(char_display_width('\t'), 0);
        assert_eq!(display_width("abc"), 3);
        assert_eq!(display_width("日本語"), 6);
        assert_eq!(display_width("a日b"), 4);
    }

    #[test]
    fn fit_cols_never_exceeds_cell_budget_for_cjk() {
        assert_eq!(fit_cols("日本語", 4), "日…");
        assert_eq!(fit_cols("日本語", 5), "日本…");
        assert_eq!(fit_cols("日本語", 6), "日本語");
        assert_eq!(fit_cols("日本語", 1), "…");
        assert_eq!(fit_cols("日本語", 0), "");
        for cols in 0..=20usize {
            let fitted = fit_cols("日本語のとても長いタイトル📄", cols);
            assert!(
                display_width(&fitted) <= cols,
                "{fitted:?} exceeds {cols} cells"
            );
        }
        let combined = "e\u{0301}cole";
        assert_eq!(display_width(combined), 5);
        assert_eq!(fit_cols(combined, 5), combined);
    }

    #[test]
    fn sanitize_multiline_keeps_lines_and_strips_escapes() {
        let input = "\x1b]52;c;Zm9v\x07line1\n\x1b[31mline2\tend\x1b[0m\r\n\u{202e}evil\u{2066}\u{0007}bell";
        assert_eq!(sanitize_multiline(input), "line1\nline2\tend\nevil bell");
        assert_eq!(sanitize_multiline("plain\n\ttext"), "plain\n\ttext");
        assert_eq!(sanitize_multiline("a\x1b[2Jb"), "ab");
        assert!(!sanitize_multiline("\x1b[31mred").contains('\u{1b}'));
    }
}
