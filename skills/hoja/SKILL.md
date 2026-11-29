---
name: hoja
description: Terminal PDF, paper, and LaTeX reader CLI for AI agents and humans inside Ghostty and Rex. Use when opening PDFs, arXiv papers, slide decks, Markdown/LaTeX notes, extracting text or 2x page PNGs, reading human highlights and notes, annotating PDFs live with colored highlights/underlines/notes, or managing a multi-document reading stack in Rex.
allowed-tools: Bash(hoja:*)
hidden: true
---

# hoja

Terminal PDF, paper, and LaTeX reader for Ghostty and Rex, built so a human and an agent can read the same document side by side.

## Start here

This file is a discovery stub, not the usage guide. The workflow content ships inside the binary, so it always matches the installed version:

```sh
hoja skills get core         # start here: workflows, CLI-first reading, troubleshooting
hoja skills get core --full  # include full command reference and JSON schemas
```

## Specialized playbooks

```sh
hoja skills get annotate     # bidirectional highlights, underlines, notes, batch study guides
hoja skills get rex          # driving a live hoja reading desk beside your agent in Rex
```

Run `hoja skills list` to see everything the installed version serves.

## Install

```sh
curl -fsSL https://hoja.crafter.run/install.sh | sh
brew install crafter-station/tap/hoja
cargo install hoja
bun add -g @crafter/hoja
```

Then `hoja setup` once for libpdfium (Homebrew bundles it) and `hoja doctor` to check graphics, theme, tectonic, and typst.

## Why hoja

- Pixel exact LaTeX: pages render as PNG through pdfium, equations are never rebuilt from extracted text
- Theme aware OKLab recolor so a paper matches the terminal while plots keep their hue
- Headless `--text` and `--png` for agents, plus `hoja ctl` to drive a live multi-document reader without stealing focus
- Layered annotations: the human layer and every agent layer are separate JSON files, so agent marks never touch human marks
- One stack per repo, so a second paper does not need a second split
- Single MIT licensed Rust binary that embeds these skills, no runtime files required
