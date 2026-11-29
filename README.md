# hoja

Theme-aware terminal paper and LaTeX reader for Ghostty and Rex, built in Rust under the MIT license.

## Quick start

```sh
cargo install --path .
hoja setup
hoja doctor
hoja 1706.03762
hoja notes.md --watch
hoja paper.tex --watch
```

## Controls (Dvorak-friendly)

- `Up` / `Down` / scroll wheel (`j`/`k` aliases): smooth vertical scroll (auto-turns page at edges)
- `Left` / `Right`: pan when zoomed, or previous / next page
- `Space` / `Shift+Space` / `PageDown` / `PageUp`: next / previous page
- `d` / `u`: half-page scroll down / up
- `g` / `G`: first / last page
- `+` / `-` / `0`: zoom in / out / reset
- `f`: toggle `fit-width` / `fit-page`
- `m`: toggle auto-cropped margins / full page
- `p` or `i`: toggle `theme` (OKLab recolor) / `paper` (original)
- `/`, `n`, `N`: full-text search with pixel highlights (`Esc` clears)
- `o`: outline modal with live filter
- Click internal link + `Backspace`: jump to citation/section and return
- Drag box or `y` / `@`: hand off crisp 2x `region.png` + `selection.md` + `meta.json` to your coding agent (path copied to clipboard)
- `q`: quit (saves position, zoom, and view state)

## Headless agent CLI

```sh
hoja 1706.03762 --text -p 4
hoja 1706.03762 --png -p 4 -o /tmp/page4.png
```

## Rex terminal plugin

```sh
hoja rex install
```

Adds four commands to Rex's command palette (`Cmd+Shift+P`):
- `Hoja: Open Paper / File`
- `Hoja: Watch File (Live LaTeX / Markdown)`
- `Hoja: Open arXiv Paper`
- `Hoja: Doctor`

Remove anytime with `hoja rex uninstall`. Also compatible with Amber (`lua/hoja/init.lua`).

## Roadmap

See `docs/big-picture.md` for the full Shaping doc and vertical slices (V1 through V6).
