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
pub enum ToolMode {
    #[default]
    Snip,
    Highlight,
    Note,
}

impl ToolMode {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Snip => "SNIP",
            Self::Highlight => "HL",
            Self::Note => "NOTE",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Snip => Self::Highlight,
            Self::Highlight => Self::Note,
            Self::Note => Self::Snip,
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
    fn next() {
        assert_eq!(ToolMode::Snip.next(), ToolMode::Highlight);
        assert_eq!(ToolMode::Highlight.next(), ToolMode::Note);
        assert_eq!(ToolMode::Note.next(), ToolMode::Snip);
        assert_eq!(ToolMode::default().badge(), "SNIP");
        assert_eq!(ToolMode::Note.badge(), "NOTE");
        assert_eq!(HighlightColor::Mint.name(), "mint");
    }
}
