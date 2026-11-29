<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./assets/logo-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="./assets/logo-light.svg" />
    <img alt="hoja" src="./assets/logo-dark.svg" width="220" />
  </picture>
</p>

<p align="center">
  Theme-aware terminal PDF, paper, and LaTeX reader for Ghostty and Rex.<br />
  Pixel-exact PDFs, continuous scroll, OKLab ink transfer, layered human and agent annotations, a per-repo document stack, and one-drag handoff to your coding agent.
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
hoja annot add paper.pdf --by fx -p 1 --match "self-attention" --color amber
hoja ctl open ./related-paper.pdf   # push a paper beside the reader, no focus stolen
hoja skills get core                # serve the embedded agent playbook
hoja rex install                    # add Hoja actions to Rex's Cmd+Shift+P palette
```

<p align="center">
  <img src="./assets/demo-math.png" alt="hoja rendering Markdown with LaTeX math in Ghostty" width="820" />
</p>

## Why

Terminal readers that convert PDFs into Markdown destroy dense LaTeX equations. Existing graphical terminal PDF viewers (`tdf`, `fancy-cat`) are AGPL-3.0 because of MuPDF, and none of them let you crop an equation straight into a coding agent pane, annotate pages side by side with an agent, or live-preview `.md` and `.tex` math.

`hoja` takes a different stance:

- **Any PDF, not just arXiv.** Books, technical docs, slide decks, arXiv preprints, remote `http(s)` URLs validated by their `%PDF-` header, and encrypted PDFs (`--password` / `HOJA_PDF_PASSWORD`) open in the same viewer, next to `.tex` and `.md` sources. Remote downloads are capped at 512 MiB and kept in the platform cache directory.
- **Pixels are the truth.** PDFs are rendered with `pdfium-render` (Apache/BSD, MIT-compatible) and presented over the Kitty Graphics Protocol, so equations stay identical to the typeset paper.
- **100+ FPS virtualized GPU scroll.** Pages virtualize in 3 layers (instant point-geometry strip, bounded 8-page LRU `PageCache`, and double-buffered 3x GPU strips pre-composited on a background worker thread). Scrolling slides the active GPU texture via Kitty `a=p` in `~0.05 ms` per frame (`c` toggles single-page mode, `D` or `--perf` shows live FPS/transport), and per-page-size auto-crop strips white margins and arXiv stamps so `fit-width` fills a narrow agent pane.
- **OKLab theme recoloring that respects diagrams, plots, and dark slides.** Instead of inverting pixels (which turns red plots cyan), `hoja` maps paper luminance to your terminal `bg` and ink to your `fg` via a cached `64^3` OKLab LUT, respects PDF `XObjectForm` transforms and clip paths, blends white-background diagrams and light-canvas charts into your dark theme, recolors hairline rules and colorbar tick margins while keeping rainbow scales and real photographs untouched, and skips dark, chromatic, or busy slide decks automatically.
- **Layered annotations, human and agent.** `Tab` cycles `SNIP`, `HL`, and `NOTE` modes, `t` / `A` opens the annotations drawer, and the agent in the next pane writes into its own layer through `hoja annot`, so its marks never overwrite yours.
- **One reader, many documents.** Every repo gets a lazy-loaded stack (opening 20+ PDFs boots in ~450 ms with human paper titles extracted from PDF metadata or page-1 typography): `b` switches, `[`/`]` or `H`/`L` walk it, `'` swaps back, `x` closes the current paper, and `T` reads annotations across the whole stack. `hoja ctl` pushes documents into the running reader from any pane.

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
| `backspace` | jump back after following a link or outline entry |
| `[` / `]` or `H` / `L` | previous / next doc in the stack |
| `b` / `'` | doc switcher (also opens a new document) / jump to the last doc |
| `x` | close the current doc |
| `B` | toggle the wide rail (needs 140 columns, hides below 130) |
| `D` | toggle live FPS, frame time, and Kitty transport HUD (`--perf` at launch) |
| `+` or `=` / `-` / `0` | zoom in / out / reset (preserves viewport center) |
| `f` / `m` / `p` (`i`) / `c` | toggle `fit-w`/`fit-p`, `crop`/`full`, `theme`/`paper`, `cont`/`page` |
| `/` then `n` `N` | full-text search with pixel highlights across visible pages (`Esc` clears) |
| `o` | outline modal with live filter |
| `Tab` or `s` / `h` / `a` | cycle or select tool mode (`SNIP`, `HL`, `NOTE`) |
| `1` `2` `3` `4` | highlight / note color (`amber`, `mint`, `sky`, `rose`) |
| drag | `SNIP` hands off 2x `region.png`, `HL` highlights text line by line (falls back to box on scans), `NOTE` opens note prompt |
| click | inspect any highlight or note (`e` edit, `d` delete, `1`-`4` color, `y` copy), add point note in `NOTE` mode, or follow internal/web link |
| `y` / `@` | hand off the visible portion of the center page to the clipboard (any tool mode) |
| `t` or `A` | open the annotations drawer (`↑` `↓` / `j` `k` move, `g` / `G` first/last, `Enter` jump, `e` edit, `dd` delete, `u` undo, `k` keep agent mark into your notes, `a` filter by author, `y` export Markdown, `/` filter, `Esc` / `t` / `q` close) |
| `v` / `T` | toggle agent layer visibility / show annotations across the whole stack |
| `?` | help overlay |
| `Esc` | clear search or close the current modal. `Esc` never quits |
| `q` / `Ctrl+C` | quit (saves reading position, view mode, zoom, fit, crop, and ink) |

## Annotations

Highlights and notes stay local, one JSON file per document and per layer:

```text
~/Library/Application Support/hoja/annotations/   # macOS annotations
~/.local/share/hoja/annotations/                  # Linux annotations
~/Library/Caches/hoja                            # macOS cache (libpdfium, downloads, stacks, handoff)
~/.cache/hoja                                    # Linux cache (libpdfium, downloads, stacks, handoff)

<hash>.json            # human layer
<hash>.<agent>.json    # one file per agent layer
<hash>.md              # Markdown export
```

Your marks render solid. Agent marks render with dashed underlines and hollow badges, so a study guide written by the agent in the next pane never looks like your own work. In the drawer, `a` filters by author and `k` keeps an agent mark by promoting it into your notes. Press `y` inside the drawer to export Markdown: `hoja` writes `<hash>.md` beside the layer files. Exports of 32 KiB or less are copied to the clipboard directly via OSC 52 (plus `pbcopy` on macOS); larger exports copy the exported file path instead.

## Bidirectional agent annotations

The agent beside you can read your marks and add its own, without writing into the human layer:

```sh
hoja annot ls paper.pdf --by human             # what you already marked
hoja annot add paper.pdf --by fx -p 3 \
  --match "scaled dot-product attention" --color mint
hoja annot add paper.pdf --by fx -p 5 \
  --rect 0.12,0.30,0.68,0.42 --color sky --note "core equation"
hoja annot clear paper.pdf --by fx             # drop that agent layer only
```

Batches land in one repaint and are all or nothing:

```sh
hoja annot apply paper.pdf - --by fx --batch study-1 <<'JSON'
[
  {"op": "add", "page": 1, "match": "scholarly works", "color": "rose", "style": "underline"},
  {"op": "note", "page": 1, "match": "Google Brain", "occurrence": 1, "note": "industry lab", "color": "mint"}
]
JSON
```

Phrase matching is reviewed by exit code: `3` means no match (with the closest page text printed), `4` means the phrase repeats (retry with `--occurrence K` or `--all`). `--dry-run` resolves every mark without writing. Full playbook:

```sh
hoja skills get annotate
```

## Multi-document control plane

One reader hosts one stack per repo, and any pane can drive it:

```sh
hoja ctl ls                                   # live readers, pid, stack, active title
hoja ctl status                               # stack, anchor block, doc count
hoja ctl open ./related-paper.pdf             # add in the background with a * badge
hoja ctl open 1706.03762 --focus -p 3         # add, focus, and land on page 3
hoja ctl switch 2                             # 1-based index or title substring
hoja ctl goto --page 7                        # jump the active document
hoja ctl peek --text                          # read the visible page without moving it
hoja ctl close 2                              # close one document
```

Readers launched from Rex export `HOJA_ANCHOR` with the spawning pane id, so `hoja ctl open` finds the right reader instead of spawning a duplicate split.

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
hoja skills get core --full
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
- `Hoja: Open Side-by-Side (New Split)`
- `Hoja: Watch File (Live LaTeX / Markdown)`
- `Hoja: Open arXiv Paper or PDF URL`
- `Hoja: Switch Document`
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
