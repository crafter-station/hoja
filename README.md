<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./assets/logo-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="./assets/logo-light.svg" />
    <img alt="hoja" src="./assets/logo-dark.svg" width="220" />
  </picture>
</p>

<p align="center">
  Theme-aware terminal PDF, paper, and LaTeX reader for Ghostty and Rex.<br />
  Pixel-exact PDFs, continuous scroll, OKLab ink transfer, highlights and notes, and one-drag handoff to your coding agent.
</p>

```sh
hoja document.pdf                   # read any PDF in your terminal theme
hoja https://example.com/paper.pdf  # open a remote PDF over http(s)
hoja paper.pdf --password 'secret'  # open an encrypted PDF
hoja 1706.03762                     # fetch and read an arXiv paper
hoja notes.md --watch               # live-compile Markdown with LaTeX ($...$, $$...$$)
hoja paper.tex --watch              # live-compile LaTeX via tectonic without losing scroll
hoja document.pdf --text -p 4       # extract page text for a coding agent
hoja document.pdf --png -p 4 -o p4.png
hoja rex install                    # add Hoja actions to Rex's Cmd+Shift+P palette
```

<p align="center">
  <img src="./assets/demo-math.png" alt="hoja rendering Markdown with LaTeX math in Ghostty" width="820" />
</p>

## Why

Terminal readers that convert PDFs into Markdown destroy dense LaTeX equations. Existing graphical terminal PDF viewers (`tdf`, `fancy-cat`) are AGPL-3.0 because of MuPDF, and none of them let you crop an equation straight into a coding agent pane, annotate pages, or live-preview `.md` and `.tex` math.

`hoja` takes a different stance:

- **Any PDF, not just arXiv.** Books, technical docs, slide decks, arXiv preprints, remote `http(s)` URLs validated by their `%PDF-` header, and encrypted PDFs (`--password` / `HOJA_PDF_PASSWORD`) open in the same viewer, next to `.tex` and `.md` sources. Remote downloads are capped at 512 MiB and kept in the platform cache directory.
- **Pixels are the truth.** PDFs are rendered with `pdfium-render` (Apache/BSD, MIT-compatible) and presented over the Kitty Graphics Protocol, so equations stay identical to the typeset paper.
- **Continuous scroll built for splits.** Pages scroll as one vertical stream with crisp page dividers (`c` toggles single-page mode), and per-page-size auto-crop strips white margins (ignoring single-page arXiv margin stamps) so `fit-width` fills a narrow agent pane.
- **OKLab theme recoloring that leaves dark slides alone.** Instead of inverting pixels (which turns red plots cyan), `hoja` maps paper luminance to your terminal `bg` and ink to your `fg` via a `64^3` OKLab LUT, preserves chroma on plots, masks raster photos, and detects dark, chromatic, or busy slide decks and leaves them untouched.
- **Local highlights, notes, and 2x agent handoff.** `Tab` cycles `SNIP`, `HL`, and `NOTE` modes, annotations persist as local JSON, `t` / `A` opens the annotations drawer where `y` exports Markdown, and dragging a box (or pressing `y` / `@` for the visible center page) renders that region at 2x and copies its `region.png` path to your clipboard.

## Install

```sh
# Shell installer (macOS & Linux prebuilt binary)
curl -fsSL https://hoja.crafter.run/install.sh | sh

# Homebrew (macOS & Linux)
brew install crafter-station/tap/hoja

# Cargo (crates.io)
cargo install hoja

# Bun / npm
bun add -g @crafter/hoja
```

Then initialize PDFium and verify your terminal:

```sh
hoja setup      # downloads and SHA-256 verifies pinned libpdfium into the cache dir
hoja doctor     # checks Kitty graphics, OSC 10/11 theme, libpdfium, tectonic, and typst
```

Optional tools for source front doors:
- `typst` for `.md` files with LaTeX math
- `tectonic` for `.tex` files

## Controls

Dvorak-friendly by default (no positional key clusters required; `j`/`k` remain available as aliases).

| Key / Input | Action |
| --- | --- |
| `↑` `↓` / wheel (`j` `k`) | smooth continuous pixel scroll (never jumps abruptly in `cont` mode) |
| `d` / `u` | half-viewport down / up |
| `space` / `PageDown` | jump to the next page top |
| `shift+space` / `PageUp` / `shift+tab` | return to the current page top, then previous page |
| `←` `→` | horizontal pan when zoomed, or previous / next page |
| `g` / `G` (`Home` / `End`) | first / last page |
| `+` or `=` / `-` / `0` | zoom in / out / reset (preserves viewport center) |
| `f` / `m` / `p` (`i`) / `c` | toggle `fit-w`/`fit-p`, `crop`/`full`, `theme`/`paper`, `cont`/`page` |
| `/` then `n` `N` | full-text search with pixel highlights across visible pages (`Esc` clears) |
| `o` | outline modal with live filter |
| `Tab` or `s` / `h` / `a` | cycle or select tool mode (`SNIP`, `HL`, `NOTE`) |
| `1` `2` `3` `4` | highlight / note color (`amber`, `mint`, `sky`, `rose`) |
| drag | `SNIP` hands off 2x `region.png`, `HL` highlights text line by line (falls back to box on scans), `NOTE` opens note prompt |
| click | inspect any highlight or note (`e` edit, `d` delete, `1`-`4` color, `y` copy), add point note in `NOTE` mode, or follow internal/web link (`backspace` jumps back) |
| `y` / `@` | hand off the visible portion of the center page to the clipboard (any tool mode) |
| `t` or `A` | open the annotations drawer (`↑` `↓` / `j` `k` move, `g` / `G` first/last, `Enter` jump, `e` edit, `dd` delete, `u` undo, `y` export Markdown, `/` filter, `Esc` / `t` / `q` close) |
| `?` | help overlay |
| `Esc` | clear search, or quit when no search is active |
| `Ctrl+C` | quit |
| `q` | quit (saves reading position, view mode, zoom, fit, crop, and ink) |

## Annotations

Highlights and notes stay local as JSON, one file per document:

```text
~/Library/Application Support/hoja/annotations/   # macOS annotations
~/.local/share/hoja/annotations/                  # Linux annotations
~/Library/Caches/hoja                            # macOS cache (libpdfium, downloads, handoff)
~/.cache/hoja                                    # Linux cache (libpdfium, downloads, handoff)
```

Press `t` or `A` to open the annotations drawer, then press `y` inside the drawer to export Markdown: `hoja` writes `<key>.md` beside the document's annotation file. Exports of 32 KiB or less are copied to the clipboard directly via OSC 52 (plus `pbcopy` on macOS); larger exports copy the exported file path instead.

## Agent handoff

Raw PDF text layers mangle math. Dragging a rectangle over an equation hands off that exact region, and pressing `y` / `@` hands off the visible portion of the center page. Both render at 2x in crisp paper ink, extract intersecting text, and write:

```text
~/.cache/hoja/handoff/<timestamp>-p<N>/
  region.png
  selection.md
  meta.json
```

The full-page render is capped at 3600 px wide. `hoja` copies the absolute path of `region.png` to your clipboard via OSC 52 (plus `pbcopy` on macOS). Paste it into `fx`, Codex, or Claude Code so the agent reads the exact equation.

Agents can also query documents directly without opening the TUI:

```sh
hoja document.pdf --text -p 4
hoja document.pdf --png -p 4 -o /tmp/page4.png --width 1800
```

## Rex terminal plugin

```sh
hoja rex install
```

Writes `lua/hoja/init.lua`, registers it in `~/.config/rex/init.lua`, runs `rex config check`, and reloads Rex automatically. Press `Cmd+Shift+P` and type `Hoja`:

<p align="center">
  <img src="./assets/rex-palette.png" alt="Hoja commands in Rex command palette" width="420" />
</p>

- `Hoja: Open PDF / Paper / File`
- `Hoja: Watch File (Live LaTeX / Markdown)`
- `Hoja: Open arXiv Paper or PDF URL`
- `Hoja: Doctor`

Remove anytime with `hoja rex uninstall`. Also compatible with [Amber](https://github.com/rawnly/amber):

```lua
{
  "crafter-station/hoja",
  main = "hoja",
}
```

## License

MIT. Built at [Crafter Station](https://crafter.run).
