---
name: core
description: Read and drive hoja from a coding agent. Load when you need to open a PDF, arXiv paper, encrypted PDF, remote PDF URL, web article, EPUB book, Typst file, Markdown or LaTeX source, extract page text or page PNGs headlessly, search every open document, write highlights as your own agent layer with hoja annot, export a literature note for Obsidian, or drive a live hoja reader with hoja ctl.
---

# hoja core

`hoja` is a terminal reader for PDFs, papers, web articles, EPUB books, Typst files, and LaTeX or Markdown source. Humans read in Ghostty or Rex. Agents use the same binary: `--text` and `--png` are headless, `hoja annot` writes your own annotation layer next to the human layer, and `hoja ctl` drives a live reader without stealing focus.

Prefer CLI reads over asking the human to paste content.

## 1. Open something

```sh
hoja paper.pdf                        # local PDF
hoja 1706.03762                       # arXiv ID, cached locally, resumes last page
hoja arxiv.org/abs/1706.03762         # arXiv URL
hoja https://example.com/deck.pdf     # remote PDF, validated by its %PDF- header
hoja https://example.com/post         # web article, converted and compiled by Typst
hoja book.epub                        # EPUB book, unpacked in memory
hoja secret.pdf --password 'hunter2'  # encrypted PDF (or HOJA_PDF_PASSWORD)
hoja notes.md --watch                 # Markdown with $...$ math and Mermaid/Graphviz diagrams, live reload
hoja paper.tex --watch                # LaTeX via tectonic, live reload
hoja notes.typ --watch                # Typst file, compiled with --root, live reload
hoja flow.mmd --watch                 # Standalone Mermaid diagram (.mmd/.mermaid), live reload
hoja graph.dot --watch                # Standalone Graphviz DOT diagram (.dot/.gv), live reload
hoja diagram open --clipboard         # Extract and open a Mermaid/DOT diagram from clipboard
hoja paper.pdf --paper                # original paper colors instead of the terminal theme
```

A web article uses `defuddle` when it is installed and a built-in HTML-to-Markdown extractor otherwise; set `HOJA_DEFUDDLE=0` to force the built-in path. Articles and EPUB books need `typst` on `PATH`.

If pdfium is missing on a fresh machine, run `hoja setup` once. `hoja doctor` prints graphics, theme, libpdfium, tectonic, typst, and tmux passthrough status.

## 2. Read headlessly

```sh
hoja paper.pdf --text                                 # every page, each prefixed with "--- page N ---"
hoja paper.pdf --text -p 4                            # one page
hoja paper.pdf --png -p 4 -o /tmp/p4.png              # 1600px wide page PNG
hoja paper.pdf --png -p 3 -o /tmp/p3.png --width 2400 # about 2x, good for equations and figures
```

`--text` is the fast path for search, quoting, and summarizing. `--png` is the fast path for figures, tables, and dense equations that text extraction mangles. Both work with no reader running and no TTY.

## 3. Write your own annotations

Every document has a human layer and one layer per agent. `--by <slug>` selects your layer, and the CLI can never write to `human`.

```sh
hoja annot add paper.pdf --by fx -p 1 --match "we only train on the WMT 2014 English-to-German dataset" --color amber
hoja annot ls paper.pdf --by agent        # what every agent marked
hoja annot ls paper.pdf --json            # machine readable items
hoja annot export paper.pdf --obsidian -o note.md   # literature note, YAML frontmatter
hoja annot clear paper.pdf --by fx        # remove your own marks
```

`hoja annot export` turns one document into a single Markdown note: page-grouped quotes, Obsidian-safe escaping, `--include-agent` to append agent layers, atomic `0600` writes with `-o`, and `--force` before replacing an existing file.

Targets resolve like the reader: a path, arXiv ID or URL, remote PDF URL, `--active` for the document the human is looking at, or nothing for the active document. Read the full playbook before writing a study guide:

```sh
hoja skills get annotate
```

## 4. Drive a live reader

A reader running in a pane exposes a control socket, so `hoja ctl` can push documents next to the human without moving their focus.

```sh
hoja ctl ls                          # live readers
hoja ctl status                      # stack, anchor, doc count, active title
hoja ctl open ./paper.pdf            # add in the background
hoja ctl open ./paper.pdf --focus    # add and focus, only when the human asked to see it
hoja ctl open 1706.03762 -p 3        # add and land on page 3
hoja ctl switch 2                    # 1-based index or title substring
hoja ctl goto --page 7               # jump the active document
hoja ctl peek --text                 # active page as text
hoja ctl peek --png -o /tmp/live.png
hoja ctl search "scaled dot-product" # search every open document in the stack
hoja ctl search "ablation" --json    # hits with title, page, snippet; bounded payload
hoja ctl close 2
```

`ctl search` is the fastest way to find a phrase without knowing which document holds it: the reply carries `hits` with the stack index, display title, page, and snippet for each match, plus `truncated` and `searched_docs` when the result was cut. An empty query or a query over 200 characters exits `1`, and `--limit` clamps to 1 through 200.

Readers started by the Rex plugin carry `HOJA_ANCHOR`, the id of the pane that launched them. Load the rex skill for that workflow:

```sh
hoja skills get rex
```

## 5. Troubleshooting

| Symptom | Fix |
| --- | --- |
| `libpdfium not found` | `hoja setup` (Homebrew bundles it, `cargo install` does not) |
| Blank, blurry, or garbled pages | `hoja doctor`, check the Kitty graphics row, retry with `--paper` |
| Wrong colors | `hoja doctor` prints the detected OSC 10/11 colors and mode 2031 support |
| `.md` math does not render | install `typst` |
| `.tex` does not compile | install `tectonic` |
| `.typ` does not render | install `typst` and check `hoja doctor` |
| web article opens empty | install `typst`; articles compile through it. Set `HOJA_DEFUDDLE=0` to skip `defuddle` and use the built-in extractor |
| EPUB fails to open | DRM-protected books are rejected on purpose |
| graphics do not show inside tmux | `hoja doctor` prints the passthrough row; run `tmux set -g allow-passthrough on` |
| `HOJA_DATA_DIR` error | use an absolute path, no `~`, no `..`, and `chmod 700` the directory |
| `ctl` reports no reader | open the document first in a pane, for example `hoja paper.pdf` |
| `annot` reports no live reader | pass an explicit target, or start the reader first |
| `exit 3` | no match or no reader: re-read the page text and retry with an exact phrase |
| `exit 4` | ambiguous match: pass `--occurrence K`, a longer phrase, or `-p <page>` |

## 6. Exit codes

| Code | Meaning |
| --- | --- |
| 0 | success |
| 1 | runtime error: bad color or style, missing pdfium, unreadable file, invalid `HOJA_DATA_DIR` |
| 2 | usage error from clap: unknown flag, missing `--by` |
| 3 | `no_match` or `no_live_reader` |
| 4 | `ambiguous`, several matches for one phrase |

Add `--full` for every flag and payload:

```sh
hoja skills get core --full
```
