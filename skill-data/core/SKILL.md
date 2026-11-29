---
name: core
description: Read and drive hoja from a coding agent. Load when you need to open a PDF, arXiv paper, encrypted PDF, remote PDF URL, Markdown or LaTeX source, extract page text or page PNGs headlessly, write highlights as your own agent layer with hoja annot, or drive a live hoja reader with hoja ctl.
---

# hoja core

`hoja` is a terminal PDF, paper, and LaTeX reader. Humans read in Ghostty or Rex. Agents use the same binary: `--text` and `--png` are headless, `hoja annot` writes your own annotation layer next to the human layer, and `hoja ctl` drives a live reader without stealing focus.

Prefer CLI reads over asking the human to paste content.

## 1. Open something

```sh
hoja paper.pdf                        # local PDF
hoja 1706.03762                       # arXiv ID, cached locally, resumes last page
hoja arxiv.org/abs/1706.03762         # arXiv URL
hoja https://example.com/deck.pdf     # remote PDF, validated by its %PDF- header
hoja secret.pdf --password 'hunter2'  # encrypted PDF (or HOJA_PDF_PASSWORD)
hoja notes.md --watch                 # Markdown with $...$ and $$...$$ math, live reload
hoja paper.tex --watch                # LaTeX via tectonic, live reload
hoja paper.pdf --paper                # original paper colors instead of the terminal theme
```

If pdfium is missing on a fresh machine, run `hoja setup` once. `hoja doctor` prints graphics, theme, libpdfium, tectonic, and typst status.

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
hoja annot clear paper.pdf --by fx        # remove your own marks
```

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
hoja ctl close 2
```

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
| `ctl` reports no reader | open the document first in a pane, for example `hoja paper.pdf` |
| `annot` reports no live reader | pass an explicit target, or start the reader first |
| `exit 3` | no match or no reader: re-read the page text and retry with an exact phrase |
| `exit 4` | ambiguous match: pass `--occurrence K`, a longer phrase, or `-p <page>` |

## 6. Exit codes

| Code | Meaning |
| --- | --- |
| 0 | success |
| 1 | runtime error: bad color or style, missing pdfium, unreadable file |
| 2 | usage error from clap: unknown flag, missing `--by` |
| 3 | `no_match` or `no_live_reader` |
| 4 | `ambiguous`, several matches for one phrase |

Add `--full` for every flag and payload:

```sh
hoja skills get core --full
```
