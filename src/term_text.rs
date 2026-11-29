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
    truncate_with_ellipsis(s, cols)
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
