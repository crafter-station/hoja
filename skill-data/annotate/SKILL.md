---
name: annotate
description: Build high signal, color coded study guides on a PDF by writing highlights, underlines, and notes into your own agent layer, next to the human layer the reader shows. Load when asked to annotate a paper, mark key contributions, extract limitations, summarize with marks, export a literature note for Obsidian, or clear and revise agent annotations.
---

# hoja annotate

`hoja annot` writes real annotations into the document store. The human sees your marks on the page in the live reader and in the annotations drawer. Each layer is a separate JSON file, so your work cannot overwrite or delete human marks.

## Read the paper first

Never annotate text you have not read. Pull the text you need:

```sh
hoja paper.pdf --text            # whole paper, cheap for search and planning
hoja paper.pdf --text -p 3       # one page
hoja paper.pdf --png -p 3 -o /tmp/p3.png   # when a table or equation is mangled as text
hoja annot ls paper.pdf --by human         # what the human already marked
```

Existing human marks tell you what the human already cares about. Do not duplicate them. The CLI cannot edit them.

## Pick exact phrases

`--match` needs text that appears verbatim in the page text you just read. Copy it from `--text` output, do not retype it from memory.

- Good: `"we only train on the WMT 2014 English-to-German dataset"`
- Bad: a paraphrase, a sentence split across a page, a phrase with a ligature or hyphen you did not copy
- Figures and tables usually need `--rect x0,y0,x1,y1` in normalized page coordinates instead

Use `--from "first phrase"` with `--to "last phrase"` to span a range on one page. Both must appear in page text, and the range is inclusive.

A phrase that repeats exits `4` and lists every match with a 1-based `occurrence`. Retry with `--occurrence 2`, or use `--all` to mark every occurrence at once. A phrase that is absent exits `3` and prints the closest page text.

## Color and style system

Use one consistent mapping per document so the human can scan by color:

| Signal | Color | Style |
| --- | --- | --- |
| Key contribution, main claim, headline result | `amber` | `highlight` |
| Limitation, caveat, threat to validity, future work | `rose` | `underline` |
| Definition, term introduction, notation | `mint` | `highlight` |
| Equation, algorithm line, code, hyperparameters | `sky` | `highlight` |

Rules that keep a guide readable:

- 1 mark per signal per section, not per sentence. A 15 page paper usually lands between 8 and 20 marks.
- Underline for anything the human should argue with. Highlight for anything they should reuse.
- `--note` attaches a note body to a highlight. For a standalone note pin, use `{"op": "note"}` in a batch.
- Always pass `--by <slug>` so `hoja annot clear --by <slug>` can undo your work later.

## Send one atomic batch

Each `annot add` call repaints. A study guide is 10 to 20 marks, so send them as one batch with `apply`:

```sh
hoja annot apply paper.pdf - --by fx --batch study-1 <<'JSON'
[
  {"op": "add", "page": 1, "match": "the Transformer, based solely on attention mechanisms", "color": "amber", "style": "highlight"},
  {"op": "add", "page": 1, "from": "dispensing with recurrence", "to": "entirely", "color": "amber", "style": "highlight"},
  {"op": "add", "page": 2, "match": "scaled dot-product attention", "color": "mint", "style": "highlight"},
  {"op": "note", "page": 1, "match": "Google Brain", "occurrence": 1, "note": "industry lab", "color": "mint"},
  {"op": "add", "page": 8, "from": "attention is not used", "to": "to the future", "color": "rose", "style": "underline"},
  {"op": "add", "page": 5, "rect": [0.12, 0.30, 0.68, 0.42], "color": "sky", "note": "core equation"}
]
JSON
```

A batch is all or nothing: the first failing item aborts the run, prints the failure with its 0-based `index`, and nothing is written. Fix the offending entry and resend the same array. Validate first when a batch is long or the phrases came from a screenshot:

```sh
hoja annot apply paper.pdf - --by fx --dry-run < marks.json
```

`--dry-run` prints `would add N marks` plus the resolved quotes and rects, with `id` and `ref` set to `null`, and writes nothing.

Single marks and one off fixes:

```sh
hoja annot add paper.pdf --by fx -p 3 --match "scaled dot-product attention" --color mint
hoja annot add paper.pdf --by fx -p 5 --rect 0.12,0.30,0.68,0.42 --color sky --note "core equation"
hoja annot add paper.pdf --by fx -p 1 --match "the" --occurrence 2 --color sky
```

## Revise without touching human marks

```sh
hoja annot ls paper.pdf --json              # every item with its ref, for example fx:12
hoja annot clear paper.pdf --by fx          # drop your layer
hoja annot clear paper.pdf --by agent       # drop every agent layer, human marks stay
hoja annot rm paper.pdf 12 13 --by fx       # remove individual marks
hoja annot note paper.pdf 12 "revised text" --by fx
```

`rm` and `note` only accept ids from your own layer and exit `3` for anything else. `clear --by agent` is the safe reset for a whole document and never touches `human`.

## Export a literature note

When the human wants the marks outside the reader, write one Markdown note instead of pasting quotes by hand:

```sh
hoja annot export paper.pdf --obsidian -o papers/attention.md   # title, key, date in YAML
hoja annot export paper.pdf --obsidian --include-agent           # to stdout, agent layers too
hoja annot export --active --json                               # markdown plus a summary
```

`--obsidian` adds YAML frontmatter, groups quotes and notes by page, and escapes characters that would otherwise turn into Obsidian syntax. `-o` writes a `0600` file atomically and refuses to replace an existing note unless you pass `--force`. Only the human layer is exported by default; add `--include-agent` to append agent layers under their own heading.

## Deliver the guide

After the batch lands, finish with a short Markdown outline for the chat, page by page, and mention the colors you used. The human reads the same marks in the reader, where agent marks render with dashed underlines and hollow badges so they are never confused with human marks.

Full flag list and payloads:

```sh
hoja skills get core --full
```
