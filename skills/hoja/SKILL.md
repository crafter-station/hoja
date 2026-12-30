---
name: hoja
description: Open, read, search, and annotate PDFs, manuals, textbooks, arXiv papers, web articles, EPUBs, Markdown math, LaTeX, and Typst with Hoja. On macOS, opens PDFs in the native 120 FPS Metal Hoja.app (Contact Sheet, GPU hover loupes, Spotlight, OKLab dark) via `hoja-mac` by default, and uses the `hoja` terminal CLI for headless agent text/PNG extraction, annotations, non-PDF formats, or explicit Ghostty/Rex terminal splits.
allowed-tools: Bash(hoja-mac:*) Bash(hoja:*)
---

# hoja

Two complementary surfaces, one local-first reading desk:

1. **`Hoja.app` (native macOS Metal desktop app, default for visual human PDF reading):** 120 FPS ProMotion Slug Bezier curves, Contact Sheet chapter navigation, live GPU hover loupes, `⌘K` sub-ms Spotlight preview, `0 ms` Silver Point OKLab dark mode, and closed-loop **E Ink Carta 1300** (monochrome) / **E Ink Kaleido Color** virtual reflectance driven by the Apple Silicon ambient light sensor.
2. **`hoja` CLI (MIT Rust binary):** headless text/PNG extraction for agents, layered bidirectional annotations (`hoja annot`), non-PDF formats (web articles, EPUB, Typst, LaTeX, Markdown, Mermaid/Graphviz diagrams), and terminal reading inside Ghostty/Rex.

## Surface Decision Rule (Important)

- **Human wants to open, browse, or read a PDF or EPUB visually on macOS (DEFAULT):**
  Use **`~/.local/bin/hoja-mac`** (NOT Rex / terminal split!).
  ```zsh
  ~/.local/bin/hoja-mac "/abs/path/to/document.pdf"
  ```
  Works for any PDF or EPUB: automatically builds/reuses the cached `.hoja-board` in `~/Library/Caches/hoja/boards/` in ~0.1-1.5s and launches `~/Applications/Hoja.app` cleanly. Running `hoja-mac` with no file argument opens the visual **Library Home** (covers, tags, workspaces, fuzzy search).
  - Open Library Home directly: `--library`
  - Jump directly to a page: `--page 42`
  - Frame a chapter Contact Sheet: `--chapter 3`
  - Open pre-filled Spotlight search: `--search "working memory"`
  - Start in OKLab dark mode: `--dark`
  - Start in E Ink Carta 1300 monochrome mode (closed-loop ALS): `--eink`
  - Start in E Ink Kaleido Color mode (closed-loop ALS): `--kaleido`
  - Also supports Finder **Open With -> Hoja**, Dock drag-and-drop, and `⌘O` inside the app.

- **Agent needs to read text/equations headlessly, write annotations, render non-PDFs, or user explicitly asks for Rex / terminal pane:**
  Use the **`hoja`** CLI. See `references/terminal-cli.md` or run:
  ```zsh
  hoja skills get core
  ```

## References

- `references/mac-app.md`: full `Hoja.app` + `hoja-mac` options, Library Home, Contact Sheet shortcuts, Finder integration, cache paths, and troubleshooting.
- `references/terminal-cli.md`: `hoja` CLI headless extraction, bidirectional annotations, web/EPUB/Typst/diagram inputs, and Rex split workflows.
