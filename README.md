<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./assets/logo-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="./assets/logo-light.svg" />
    <img alt="hoja" src="./assets/logo-dark.svg" width="220" />
  </picture>
</p>

<p align="center">
  Theme-aware terminal paper and LaTeX reader for Ghostty and Rex.<br />
  Pixel-exact equations, OKLab ink transfer, and one-drag handoff to your coding agent.
</p>

```sh
hoja 1706.03762                     # fetch and read an arXiv paper in your terminal theme
hoja notes.md --watch               # live-compile Markdown with LaTeX ($...$, $$...$$)
hoja paper.tex --watch              # live-compile LaTeX via tectonic without losing scroll
hoja 1706.03762 --text -p 4         # extract page text for a coding agent
hoja 1706.03762 --png -p 4 -o p4.png
hoja rex install                    # add Hoja actions to Rex's Cmd+Shift+P palette
```

<p align="center">
  <img src="./assets/demo-math.png" alt="hoja rendering Markdown with LaTeX math in Ghostty" width="820" />
</p>

## Why

Terminal readers that convert PDFs into Markdown destroy dense LaTeX equations. Existing graphical terminal PDF viewers (`tdf`, `fancy-cat`) are AGPL-3.0 because of MuPDF, and none of them let you crop an equation straight into a coding agent pane or live-preview `.md` and `.tex` math.

`hoja` takes a different stance:

- **Pixels are the truth.** PDFs are rendered with `pdfium-render` (Apache/BSD, MIT-compatible) and presented over the Kitty Graphics Protocol, so equations stay identical to the typeset paper.
- **OKLab theme recoloring.** Instead of inverting pixels (which turns red plots cyan), `hoja` maps paper luminance to your terminal `bg` and ink to your `fg` via a `64^3` OKLab LUT while preserving chroma on plots and masking out raster photos. Full-page scans still recolor cleanly.
- **Built for splits beside a coding agent.** Odd/even auto-crop strips white margins (and ignores single-page arXiv margin stamps), `fit-width` fills the pane, and dragging a box over any equation writes a crisp 2x `region.png` bundle and copies its path straight to your clipboard.
- **One pipeline for PDF, arXiv, `.tex`, and `.md`.** Markdown with `$...$`/`$$...$$` compiles through `typst` (`cmarker` + `mitex`, ~100 ms warm) and `.tex` compiles through `tectonic`, then both enter the same viewer with search, outline, zoom, and live `--watch`.

## Install

```sh
cargo install --git https://github.com/crafter-station/hoja
hoja setup      # downloads and SHA-256 verifies pinned libpdfium into ~/.cache/hoja/lib
hoja doctor     # checks Kitty graphics, OSC 10/11 theme, libpdfium, tectonic, and typst
```

Optional tools for source front doors:
- `typst` for `.md` files with LaTeX math
- `tectonic` for `.tex` files

## Controls

Dvorak-friendly by default (no positional key clusters required; `j`/`k` remain available as aliases).

| Key / Input | Action |
| --- | --- |
| `↑` `↓` / wheel (`j` `k`) | smooth vertical scroll (auto-turns page at edges) |
| `←` `→` | horizontal pan when zoomed, or previous / next page |
| `space` / `shift+space` | next / previous page |
| `d` / `u` | half-page down / up |
| `g` / `G` | first / last page |
| `+` `-` `0` | zoom in / zoom out / reset |
| `f` | toggle `fit-w` (fit width) and `fit-p` (fit page) |
| `m` | toggle auto-cropped margins (`crop` / `full`) |
| `p` / `i` | toggle `theme` (OKLab recolor) and `paper` (original) |
| `/` then `n` `N` | full-text search with pixel highlights (`esc` clears) |
| `o` | outline modal with live filter |
| click link / `backspace` | follow internal citation or section link / jump back |
| drag box or `y` / `@` | hand off 2x `region.png` + text + `meta.json` to clipboard |
| `q` | quit (saves page, scroll, zoom, fit, crop, and ink) |

## Agent handoff

Raw PDF text layers mangle math. Dragging a rectangle over an equation (or pressing `y` / `@` for the visible viewport) renders that exact region at 2x in crisp paper ink, extracts intersecting text, writes:

```text
~/.cache/hoja/handoff/<timestamp>-p<N>/
  region.png
  selection.md
  meta.json
```

and copies the absolute path of `region.png` to your clipboard via OSC 52 (plus `pbcopy` on macOS). Paste it into `fx`, Codex, or Claude Code so the agent reads the exact equation.

Agents can also query documents directly without opening the TUI:

```sh
hoja 1706.03762 --text -p 4
hoja 1706.03762 --png -p 4 -o /tmp/page4.png --width 1800
```

## Rex terminal plugin

```sh
hoja rex install
```

Writes `lua/hoja/init.lua`, registers it in `~/.config/rex/init.lua`, runs `rex config check`, and reloads Rex automatically. Press `Cmd+Shift+P` and type `Hoja`:

<p align="center">
  <img src="./assets/rex-palette.png" alt="Hoja commands in Rex command palette" width="420" />
</p>

- `Hoja: Open Paper / File`
- `Hoja: Watch File (Live LaTeX / Markdown)`
- `Hoja: Open arXiv Paper`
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
