use crate::theme::Rgb;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    #[default]
    Continuous,
    Single,
}

impl ViewMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Continuous => "cont",
            Self::Single => "page",
        }
    }

    pub fn as_state(self) -> &'static str {
        match self {
            Self::Continuous => "cont",
            Self::Single => "page",
        }
    }

    pub fn parse(s: &str) -> Self {
        if s.trim() == "page" {
            Self::Single
        } else {
            Self::Continuous
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Continuous => Self::Single,
            Self::Single => Self::Continuous,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpreadMode {
    #[default]
    Single,
    Dual,
}

impl SpreadMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::Single => Self::Dual,
            Self::Dual => Self::Single,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Single => "1up",
            Self::Dual => "2up",
        }
    }
}

pub const SPREAD_MIN_COLS: u16 = 160;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolMode {
    #[default]
    Read,
    Snip,
    Highlight,
    Note,
}

impl ToolMode {
    pub fn pill(self) -> &'static str {
        match self {
            Self::Read => "READ",
            Self::Snip => "SNIP",
            Self::Highlight => "HL",
            Self::Note => "NOTE",
        }
    }

    #[allow(dead_code)]
    pub fn hint(self) -> &'static str {
        match self {
            Self::Read => "drag to select text",
            Self::Snip => "drag to snip",
            Self::Highlight => "drag to highlight",
            Self::Note => "drag or click for note",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Read => Self::Snip,
            Self::Snip => Self::Highlight,
            Self::Highlight => Self::Note,
            Self::Note => Self::Read,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HighlightColor {
    #[default]
    Amber,
    Mint,
    Sky,
    Rose,
}

impl HighlightColor {
    pub fn rgb(self) -> Rgb {
        match self {
            Self::Amber => Rgb::new(0xf5, 0x9e, 0x0b),
            Self::Mint => Rgb::new(0x34, 0xd3, 0x99),
            Self::Sky => Rgb::new(0x38, 0xbd, 0xf8),
            Self::Rose => Rgb::new(0xfb, 0x71, 0x85),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Amber => "amber",
            Self::Mint => "mint",
            Self::Sky => "sky",
            Self::Rose => "rose",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "mint" => Self::Mint,
            "sky" => Self::Sky,
            "rose" => Self::Rose,
            _ => Self::Amber,
        }
    }

    pub fn from_digit(d: char) -> Option<Self> {
        match d {
            '1' => Some(Self::Amber),
            '2' => Some(Self::Mint),
            '3' => Some(Self::Sky),
            '4' => Some(Self::Rose),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_digit() {
        assert_eq!(HighlightColor::from_digit('1'), Some(HighlightColor::Amber));
        assert_eq!(HighlightColor::from_digit('4'), Some(HighlightColor::Rose));
        assert_eq!(HighlightColor::from_digit('0'), None);
        assert_eq!(HighlightColor::from_digit('x'), None);
    }

    #[test]
    fn parse() {
        assert_eq!(HighlightColor::parse("MINT"), HighlightColor::Mint);
        assert_eq!(HighlightColor::parse(" sky "), HighlightColor::Sky);
        assert_eq!(HighlightColor::parse("nope"), HighlightColor::Amber);
        assert_eq!(ViewMode::parse("page"), ViewMode::Single);
        assert_eq!(ViewMode::parse("weird"), ViewMode::Continuous);
    }

    #[test]
    fn toggle() {
        assert_eq!(ViewMode::Continuous.toggle(), ViewMode::Single);
        assert_eq!(ViewMode::Single.toggle(), ViewMode::Continuous);
        assert_eq!(ViewMode::default().label(), "cont");
        assert_eq!(ViewMode::Single.as_state(), "page");
    }

    #[test]
    fn spread_toggle() {
        assert_eq!(SpreadMode::default(), SpreadMode::Single);
        assert_eq!(SpreadMode::Single.toggle(), SpreadMode::Dual);
        assert_eq!(SpreadMode::Dual.toggle(), SpreadMode::Single);
        assert_eq!(SpreadMode::default().toggle().toggle(), SpreadMode::Single);
    }

    #[test]
    fn spread_label() {
        assert_eq!(SpreadMode::Single.label(), "1up");
        assert_eq!(SpreadMode::Dual.label(), "2up");
        assert_eq!(SPREAD_MIN_COLS, 160);
    }

    #[test]
    fn next() {
        assert_eq!(ToolMode::default(), ToolMode::Read);
        assert_eq!(ToolMode::Read.next(), ToolMode::Snip);
        assert_eq!(ToolMode::Snip.next(), ToolMode::Highlight);
        assert_eq!(ToolMode::Highlight.next(), ToolMode::Note);
        assert_eq!(ToolMode::Note.next(), ToolMode::Read);
        assert_eq!(ToolMode::default().pill(), "READ");
        assert_eq!(ToolMode::Snip.pill(), "SNIP");
        assert_eq!(ToolMode::Highlight.pill(), "HL");
        assert_eq!(ToolMode::Note.pill(), "NOTE");
        assert_eq!(HighlightColor::Mint.name(), "mint");
    }

    #[test]
    fn tool_cycle_returns_to_read_after_four_steps() {
        let mut tool = ToolMode::default();
        let mut seen = Vec::new();
        for _ in 0..4 {
            seen.push(tool);
            tool = tool.next();
        }
        assert_eq!(
            seen,
            vec![
                ToolMode::Read,
                ToolMode::Snip,
                ToolMode::Highlight,
                ToolMode::Note
            ]
        );
        assert_eq!(tool, ToolMode::Read);
    }

    #[test]
    fn tool_hints_match_pills() {
        assert_eq!(ToolMode::Read.hint(), "drag to select text");
        assert_eq!(ToolMode::Snip.hint(), "drag to snip");
        assert_eq!(ToolMode::Highlight.hint(), "drag to highlight");
        assert_eq!(ToolMode::Note.hint(), "drag or click for note");
    }
}
