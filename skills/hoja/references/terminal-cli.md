# hoja Terminal CLI Reference (Headless Extraction, Annotations & Rex)

Use the `hoja` CLI when:
- An agent needs to extract text or 2x page PNGs headlessly (`hoja --text`, `hoja --png`).
- Writing or exporting bidirectional agent annotations (`hoja annot`, Obsidian export).
- Opening non-PDF formats: web articles (`https://...`), EPUB books, Typst (`.typ --watch`), LaTeX (`.tex --watch`), Markdown math (`.md --watch`), or Mermaid/Graphviz diagrams (`hoja diagram`).
- The user explicitly asks to open a document inside a Ghostty or Rex terminal split.

## Embedded Version-Matched Playbooks

The `hoja` binary embeds its full, version-matched playbooks:

```zsh
hoja skills get core         # workflows, CLI-first reading, troubleshooting
hoja skills get core --full  # full command reference and JSON schemas
hoja skills get annotate     # bidirectional highlights, underlines, notes, Obsidian export
hoja skills get rex          # driving a live hoja reading desk beside your agent in Rex
```

Run `hoja skills list` to inspect all embedded playbooks.

## Common Agent Commands

```zsh
hoja --text "/abs/path/to/doc.pdf"             # extract clean text per page
hoja --png "/abs/path/to/doc.pdf" --page 5     # render 2x paper-ink PNG for vision
hoja annot ls "/abs/path/to/doc.pdf"           # inspect existing highlights & notes
hoja annot export --active --obsidian -o note.md
hoja doctor                                    # verify pdfium, typst, tectonic, terminal graphics
```
