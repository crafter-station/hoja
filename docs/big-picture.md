# hoja - Big Picture

**Selected shape:** B (Page-first with `pdfium-render`, OKLab theme recolor, Kitty Graphics Protocol, and Typst/Tectonic front doors)

---

## Frame

### Problem
- Terminal readers that convert PDFs to text (`leaf`) destroy dense LaTeX equations.
- Existing graphical terminal PDF readers (`tdf`, `fancy-cat`) are AGPL-3.0 (MuPDF), lack narrow-pane ergonomics next to a coding agent, lack arXiv/LaTeX front doors, and cannot hand an equation crop to a multimodal agent.
- Reading papers in Preview/Skim forces a white-window context switch away from Ghostty/Rex.

### Outcome
- Open any local PDF, arXiv ID/URL, `.tex`, or `.md` with LaTeX in Ghostty or Rex.
- Equations render pixel-exact with theme-aware OKLab recoloring (preserving plot hues and keeping raster photos intact).
- Readable in a narrow split beside a coding agent, with Dvorak-friendly keys and one-gesture agent handoff (`region.png` + text + metadata).
- MIT licensed, clean single Rust binary.

---

## Shape

### Fit Check (R x B)

| Req | Requirement | Status | B |
| --- | --- | --- | --- |
| R0 | Read academic papers in Ghostty and Rex with equations and figures as faithful as the PDF, colored to match the terminal theme | Core goal | ✅ |
| R1 | Equations shown exactly as typeset, never rebuilt from extracted text | Must-have | ✅ |
| R2 | Page colors follow terminal bg/fg while colored plots keep their hue, raster photos stay original, and full-page scans still recolor | Must-have | ✅ |
| R3 | `.md` files render `$...$` and `$$...$$` as typeset math | Must-have | ✅ |
| R4 | `.tex` files open and show the compiled document with `--watch` | Must-have | ✅ |
| R5 | Full-text search with visible match highlighting and jumping (`/`, `n`/`N`) | Must-have | ✅ |
| R6 | Yank visible text (`y`) and hand a cropped region (`region.png` + text + metadata) to a coding agent | Must-have | ✅ |
| R7 | MIT license, single tool; Homebrew bundles `libpdfium`, `cargo install` uses explicit `hoja setup` | Must-have | ✅ |
| R8 | Warm page turn < 100 ms p95, first page < 500 ms on Apple Silicon | Must-have | ✅ |
| R9 | Works in Ghostty and Rex locally, with `hoja doctor` capability check | Must-have | ✅ |
| R10 | Body text readable in a narrow split (~60-80 cols) beside an agent via auto-crop | Must-have | ✅ |
| R11 | No positional key clusters (Dvorak-friendly; `j`/`k` aliases only) | Must-have | ✅ |
| R12 | Crisp re-render on terminal resize or zoom | Must-have | ✅ |
| R13 | Open arXiv IDs and URLs directly with local cache and resume position | Must-have | ✅ |
| R14 | Follows live light/dark theme switch without restarting | Nice-to-have | ❌ |
| R15 | Opens from Rex `Cmd+Shift+P` into a split pane via Lua plugin | Nice-to-have | ❌ |
| R16 | Internal links (citations, refs, outline `o`) navigable with Backspace | Nice-to-have | ✅ |

### Parts

| Part | Mechanism | Flag |
| --- | --- | :--: |
| B1 | `pdfium-render` loaded at runtime (`hoja setup` downloads pinned SHA-256 `libpdfium`, brew bundles it) | |
| B2 | OKLab lightness transfer with chroma preservation (`64^3` LUT) + `FPDF_PAGEOBJ_IMAGE` mask (full-page scan exception); `theme`/`paper` toggle | |
| B3 | Kitty Graphics presenter (`f=32,o=z`, `t=t` local / `t=d` direct, source-rect placement, `z=1` overlays) + `hoja doctor` | |
| B4 | Segment-based layout planner: odd/even auto-crop + fit-width + zoom/pan (seam for future column ribbon) | |
| B5 | Theme detection via OSC 10/11/4 at startup + focus-in (`CSI ?1004h`) + mode 2031 | ⚠️ |
| B6 | Agent handoff: SGR 1006 box drag or `y` viewport -> `~/.cache/hoja/handoff/<ts>/{region.png, selection.md, meta.json}` + clipboard path + `--text`/`--png` | |
| B7 | Front doors: PDF, `arxiv:<id>`/URL cache + resume, `.tex` (`tectonic`), `.md` (`typst` + vendored `cmarker`/`mitex`) + `--watch` | |
| B8 | Text index, `/` search with `z=1` highlights, `o` outline, link click + Backspace | |
| B9 | Rex Lua plugin (`lua/hoja/init.lua`) for `Cmd+Shift+P` | ⚠️ |

---

## Slices

| Slice | Name | Status | Scope | Demo |
| --- | --- | --- | --- | --- |
| V1 | Themed page + doctor | ✅ COMPLETE | `hoja setup`, `hoja doctor`, `pdfium-render`, OSC 10/11, OKLab recolor + raster/scan mask, Kitty presenter, Dvorak nav, `p`/`i` toggle | `hoja doctor && hoja fixtures/1706.03762.pdf` in Ghostty and Rex |
| V2 | Fits the pane + live theme | ✅ COMPLETE | Odd/even auto-crop, segment planner, fit-width, zoom/pan, source-rect smooth scroll, resize, live re-theme | Open in narrow split beside agent, drag divider, flip dark/light |
| V3 | Agent handoff | ✅ COMPLETE | SGR 1006 box drag + `y` viewport -> `{region.png, selection.md, meta.json}` + clipboard + `--text`/`--png` | Drag box around equation, paste into agent pane |
| V4 | arXiv front door + resume | ✅ COMPLETE | `hoja 1706.03762` / URL cache, offline support, save/restore reading position | Cold < 3s, warm < 300ms, resumes exact spot |
| V5 | Navigate | ✅ COMPLETE | `/` search with pixel highlights, `n`/`N`, `o` outline, link click + Backspace | `/attention`, jump via `o`, click citation, Backspace |
| V6 | `.tex` and `.md` front doors | ✅ COMPLETE | `tectonic` for `.tex`, `typst` (`cmarker` + `mitex`) for `.md` at pane width + `--watch` | `hoja notes.md --watch` and `hoja paper.tex --watch` |
