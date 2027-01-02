# Hoja.app (macOS Native Metal Spatial Desk)

`Hoja.app` lives at `~/Applications/Hoja.app` with its CLI launcher at `~/.local/bin/hoja-mac`.

## Opening PDFs & EPUBs from an Agent or Shell

Always pass an absolute path to `hoja-mac` (supports `.pdf`, `.epub`, and `.hoja-board`):

```zsh
# Open any PDF or EPUB (EPUB compiles on the fly via bundled Typst helper -> cached .hoja-board)
~/.local/bin/hoja-mac "/abs/path/to/manual.pdf"
~/.local/bin/hoja-mac "/abs/path/to/book.epub"

# Open directly on a specific 1-based page in Book View
~/.local/bin/hoja-mac "/abs/path/to/manual.pdf" --page 12

# Open on a specific 0-based chapter Contact Sheet on the Infinite Canvas
~/.local/bin/hoja-mac "/abs/path/to/manual.pdf" --chapter 4

# Open with Spotlight search pre-filled
~/.local/bin/hoja-mac "/abs/path/to/manual.pdf" --search "DS 014"

# Start in Silver Point OKLab dark mode
~/.local/bin/hoja-mac "/abs/path/to/manual.pdf" --dark

# Start in the Natural Book Paper theme (adaptive cellulose + 3D page-vault lighting; does not switch to Book View)
~/.local/bin/hoja-mac "/abs/path/to/manual.pdf" --book

# Start in E Ink Carta 1300 monochrome or E Ink Kaleido Color mode (ambient ALS)
~/.local/bin/hoja-mac "/abs/path/to/manual.pdf" --eink
~/.local/bin/hoja-mac "/abs/path/to/manual.pdf" --kaleido

# Force re-indexing if a PDF or EPUB changed in place (normally handled automatically)
~/.local/bin/hoja-mac "/abs/path/to/manual.pdf" --rebuild

# Open the visual Library Home (all documents, tags, workspaces, fuzzy search)
~/.local/bin/hoja-mac
~/.local/bin/hoja-mac --library
```

Launch flags apply only when `Hoja.app` is not already running. If it is open, `hoja-mac` opens the document in the existing window and ignores them.

## Finder & GUI Ways for Humans

- Click **Hoja** in `~/Applications/Hoja.app` (or Spotlight) to land directly in the visual **Library Home** with all your covers, tags, workspaces, and fuzzy search.
- Press **`⌘⇧L`** or **`⌘↑`** (or click the **Library** icon next to the sidebar toggle) from any open book to jump back to Library Home; press **`⌘⇧L`** or click **Resume** to return straight to your exact reading camera.
- Press **`⌘O`** inside `Hoja.app` to pick any PDF or EPUB (imports into Library Home when browsing, or opens directly when reading).
- Right-click any `.pdf` or `.epub` in Finder -> **Open With -> Hoja**, or drag onto `Hoja.app` / the Library grid / any Workspace or Tag row.
- On every launch, the window fills the full width and height of the available screen area, leaving the menu bar and Dock uncovered. It stays a regular window, so you can still move or resize it.

## Canvas & Book View

The reader has two separate views. Switch with **`V`**, **`⌘⇧B`**, the **Canvas | Book** control in the top bar, or the **View** menu. Zooming never switches between them.

- **Infinite Canvas:** all pages laid out in space for free 2D zoom and pan. New documents open here.
- **Book View:** an open book with 3D page turns. It uses a 2-page spread when one fits and a single page otherwise. Landscape slide decks skip the page-turn effect.

`Hoja.app` remembers the view and any manual 1-page or 2-page choice for each document.

## Keyboard & Navigation Cheatsheet

| Control | Action |
|---|---|
| `⌘⇧L` / `⌘↑` / top Library icon | Toggle **Visual Library Home** (all documents contact sheet, tags, fuzzy search, grid/list) |
| `⌘I` / `Space` (in Library) | Open **Tags & Document Info** floating paper inspector (batch-tag multi-select with `⌘`/`⇧`-click) |
| `⌘F` / `/` / type (in Library) | Instant **Fuzzy Search** across titles, `#tags`, workspaces, and filenames |
| `⌘B` / `⌃⌘S` | Toggle floating **Hoja índice** sidebar (`Library` / `Index` / `Notes` tabs) |
| `⌘⇧I` | Jump straight to the **Book Index** tab (hierarchical PDF outline + personal bookmarks) |
| `⌘⇧A` | Jump straight to the **Notes & Highlights** tab in the sidebar |
| `⌘D` | Toggle a local **Personal Bookmark** on the current page (non-destructive, never mutates the PDF) |
| `⌘⇧N` | Create a new **Workspace** inline |
| `⌘⇧F` | Filter active sidebar tab (**Library**, **Index**, or **Notes**) |
| `⌥⌘↑` / `⌥⌘↓` | Switch to previous / next PDF in active workspace |
| Double-click word / drag text | Select text (`⌘C` copy, floating **Highlight / Define / Underline / Note** pill + instant offline **EN → ES** translation strip for 1-3 words; `D` / `⌘⌃D` full dictionary card, `1`-`4` colors, `U` underline, `N` note) |
| 3-finger tap / Force Click / right-click word | Open full local-first **Oxford EN → ES / English / Sinónimos** dictionary card with offline pronunciation & **Guardar en notas** |
| `⇧H` / `⌘⇧H` / top pen icon | Toggle **Quick Highlight mode** (1-gesture double-click or drag highlights instantly) |
| Click highlight | Open inline **Note / Color / Style / Delete** inspector (or **Keep** for agent layers) |
| `V` / `⌘⇧B` / top **Canvas \| Book** | Switch between **Infinite Canvas** and **Book View** |
| `Tab` / bottom `↗↙` | Toggle **Reading <-> Chapter Contact Sheet** on the Infinite Canvas |
| `0` / `⇧Tab` / `⌘0` | Toggle **Whole Book Spatial Map** on the Infinite Canvas |
| Hover bottom ticks | **Live GPU Loupe** preview card + mint ring on canvas (mint ticks = figures, orange ticks = search hits) |
| Click / drag ticks | Fly straight to that page at 120 FPS |
| Top breadcrumb pill / `C` / `⌘\` | **Visual Chapter Switcher** with live Metal thumbnails + filter |
| `⌘K` / `⌘F` / `/` | **Sub-ms Spotlight** search with live right-hand GPU preview (`p 42` jumps to page 42) |
| `1` / `2` | 1-page / 2-page spread. In Book View this overrides the automatic choice for that document |
| `←` `→` / `↑` `↓` / `Space` / trackpad swipe | Page turns and reading scroll. In Book View, quick presses chain several leaves, holding a key riffles through pages, and a horizontal trackpad swipe drags the leaf |
| Click / drag outer page margin (Book View) | Turn the page when the book is fitted to the window. Text selection still takes priority over text |
| Jump to a chapter, index entry, search result, or history (Book View) | Short riffle through the pages in between |
| `[` `]` / `⌥←` `⌥→` | Previous / next chapter |
| `⌫` / `⌘[` / `⌘]` | Jump-history back / forward |
| `T` | Cycle reading theme (**Warm Paper -> Silver Point Dark -> Natural Book Paper -> E Ink Carta 1300 -> E Ink Kaleido Color**) |
| `E` | Instant toggle **Natural Book Paper / E Ink (Carta / Kaleido)** <-> **Warm Paper / Dark** |
| `S` | Toggle layered **Page-Turn Paper Foley** sound (OFF by default, auto-softens `-6 dB` over rapid turns) |
| `⇧E` / top sliders icon | Open **Paper & E Ink Lab** popover (live ALS lux/CCT/WR telemetry, **Match Room Light** 1-shot FaceTime probe, Light Angle, Page Vault & Falloff, Book View & Cover parity, Frontlight, Contrast, Cellulose Grain, 16-Level Photo Dither, Kaleido Chroma, Glossy/Nano-Texture, opt-in Mac Backlight Sync) |
| `⌘O` | Open another PDF |
| `D` | Toggle Metal & ALS optical telemetry HUD |

## Cache & Paths

- App bundle: `~/Applications/Hoja.app` (with `Contents/Resources/AppIcon.icns`)
- Helper engine: `~/Applications/Hoja.app/Contents/Helpers/hoja-board`
- EPUB helper: `~/Applications/Hoja.app/Contents/Helpers/hoja` (`hoja epub-pdf <path> --json`)
- Board cache: `~/Library/Caches/hoja/boards/<slug>-<sha16>.hoja-board` (boards from older builds are rebuilt automatically when the source file is available)
- EPUB compiled PDF cache: `~/Library/Caches/hoja/epub/<key>.pdf`
- Cover cache (`0600` Light/Dark): `~/Library/Caches/hoja/covers/`
- Workspaces & recents: `~/Library/Application Support/Hoja/workspaces.json`
- Annotations v2 sidecars (shared with `hoja annot`): `~/Library/Application Support/Hoja/annotations/<doc_hash>.json` (+ `<doc_hash>.<agent>.json`)

## Reading & Writing Annotations via CLI (for Agents)

```zsh
# List recent highlights/words across ALL PDFs (resolves titles, paths & workspaces)
~/.local/bin/hoja annot recent --days 7 --by human --json

# List annotations for one specific PDF
~/.local/bin/hoja annot ls "/abs/path/to/book.pdf" --by human --json

# Add an agent definition/translation layer (renders live in Hoja.app as dotted underline)
~/.local/bin/hoja annot add "/abs/path/to/book.pdf" --by dash --style underline --color sky -p 3 --match "speckled" --note "moteado, con manchas"

# Export to Obsidian Markdown
~/.local/bin/hoja annot export "/abs/path/to/book.pdf" --obsidian -o "/abs/path/to/notes.md"
```
