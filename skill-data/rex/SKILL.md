---
name: rex
description: Drive hoja from a coding agent in Rex. Load when a paper should appear beside the agent pane, when you need to see what the human is reading, when you search across every open document in the stack, when you push documents into a live reader in the background, or when you need a split fallback because no reader is running.
---

# hoja in Rex

Rex is the terminal where the human and the agent share a window. `hoja` runs as a real reader in one pane, and `hoja ctl` lets the agent pane inspect and steer it without stealing focus.

## Check what is open

Start here. `ctl ls --json` lists the live readers this user has:

```sh
hoja ctl ls --json
```

Each entry carries `pid`, `socket`, `stack_key`, `stack_name`, `repo_root`, `cwd`, `rex_block`, `anchor_block`, `active_title`, `doc_count`, `started_ms`, and `last_focus_ms`.

- `anchor_block` is the pane id that launched the reader through `HOJA_ANCHOR`
- `stack_name` is the repo or directory the reader belongs to
- `active_title` is what the human is looking at

Human readable form:

```sh
hoja ctl ls
hoja ctl status
```

`hoja ctl status` prints `pid <pid>  stack <name>  anchor <block|->  <n> docs  <active title>`. `--json` prints the reader's status payload unchanged, which includes the open document list when the reader reports one.

No reader prints `no live hoja readers` and exits `0`. A command that needs a reader exits `3` with `error: "no_live_reader"`, so use the split fallback below.

## Read what the human is reading

```sh
hoja ctl peek --text                 # active page as text
hoja ctl peek --png -o /tmp/live.png # active page as PNG
```

`peek` never moves the reader. Use it to answer questions about the page in front of the human, and `hoja <source> --text -p <N>` for full document reads.

The annotation store is available too, and `--active` targets whatever the reader shows:

```sh
hoja annot ls --active --by human    # the human's marks on the visible document
hoja annot ls --active --json
```

## Push a document without stealing focus

```sh
hoja ctl open ./related-paper.pdf
hoja ctl open 1706.03762 -p 3
hoja ctl open ./paper.pdf --find "attention"
```

A background open appends the document to the stack, marked with a `*` badge in the status bar until the human reads it. The human keeps their reading position and switches when ready. This is the default, use it unless the human explicitly asked to look now.

```sh
hoja ctl open ./paper.pdf --focus   # only when the human said "show me"
```

Same for navigation and cleanup:

```sh
hoja ctl switch 2                  # 1-based index or title substring
hoja ctl goto --page 7             # jump the active document
hoja ctl goto --page 7 --doc 2     # jump a specific document
hoja ctl close 2                   # close a document
hoja ctl close                     # close the active one
```

If several readers are running, pass `--pid <PID>` or `--block <BLOCK>` to pick one.

## Use the Rex plugin actions

After `hoja rex install`, the palette (`Cmd+Shift+P`) offers:

| Action | Behavior |
| --- | --- |
| `Hoja: Open PDF / Paper / File` | Reuses the live reader anchored to this pane, otherwise opens a split |
| `Hoja: Open Side-by-Side (New Split)` | Always a new split, for two papers next to each other |
| `Hoja: Watch File (Live LaTeX / Markdown)` | New split with `--watch` (`.md`, `.tex`, `.typ`, `.mmd`, `.dot`, `.pdf`) |
| `Hoja: Open arXiv Paper or PDF URL` | Reuses the live reader, otherwise opens a split |
| `Hoja: Preview Diagram` | Scans the current pane (with clipboard fallback) for Mermaid or Graphviz diagrams and opens a Quick Look floating layer (`q` dismisses) |
| `Hoja: Open Diagram in Split` | Scans the current pane (with clipboard fallback) and opens the diagram in the anchored `hoja` side split |
| `Hoja: Preview Diagram from Clipboard` | Renders a Mermaid or Graphviz diagram from the clipboard in a Quick Look floating layer |
| `Hoja: Switch Document` | Picks from the open stack and switches |
| `Hoja: Doctor` | Runs `hoja doctor` in a split |

Splits launched by the plugin export `HOJA_ANCHOR` with the spawning pane id, so later `hoja ctl open` calls find the same reader instead of spawning duplicates. The plugin reuses the live reader through `hoja ctl open --focus` before it opens a new split.

## Multi document reading

The reader keeps one stack per repo. Inside the TUI the human moves with `[` and `]` for previous and next document, `b` for the switcher, `'` for the last document, `x` to close one, and `T` to read annotations across the whole stack. Each document remembers its own page and zoom.

This means you do not need a second split for a second paper. Push it with `hoja ctl open` and let the human switch.

## Search the whole stack

When you do not know which paper holds a phrase, ask the reader instead of opening each one:

```sh
hoja ctl search "scaled dot-product attention"
hoja ctl search "ablation" --limit 20 --json
```

Hits carry the document title, the 1-based page, and a snippet, so you can read the page with `hoja ctl switch` plus `hoja ctl goto --page N`, or with `hoja <source> --text -p N`. The JSON reply also reports `truncated` and `searched_docs` when the stack was too large for one frame. Inside the TUI the human gets the same index with `F`, and `Backspace` returns them to where they started.

## Split fallback

No reader is running, `ctl` exits `3`, or the human asked for a fresh pane:

```sh
hoja paper.pdf              # opens the reader in this pane
```

From Lua, the plugin does the same through `rex.session.new_split` with a `com.superlogical.terminal.shell` block. From a normal shell inside Rex, run `hoja paper.pdf` in a new split and keep your agent pane focused.

## Rules

- Background unless asked. `--focus` on every push is the fastest way to lose the human's place.
- One reader per pane. Do not spawn a second reader for a document that is already in the stack; `hoja ctl switch` is enough.
- `peek` for reading, `open` for pushing, `goto` for pointing. Never reopen a document to navigate it.
- Annotations written from the agent pane land in your own layer, next to the human layer. Load the annotate skill before writing marks:

```sh
hoja skills get annotate
```

Full flag list and payloads:

```sh
hoja skills get core --full
```
