# hoja command reference

Exact flag surface, payloads, and exit codes for the installed binary.

## `hoja [OPTIONS] [SOURCE]...`

| Argument or flag | Meaning |
| --- | --- |
| `[SOURCE]...` | PDF path, `http(s)` PDF URL, arXiv ID, arXiv URL, `.tex` file, or `.md` file |
| `--paper` | Start in original paper colors instead of the terminal theme |
| `-w`, `--watch` | Watch a local `.tex`, `.md`, or `.pdf` and reload live |
| `--password <PASS>` | Password for an encrypted PDF, falls back to `HOJA_PDF_PASSWORD` |
| `--text` | Print extracted text instead of opening the reader |
| `-p`, `--page <PAGE>` | 1-based page for `--text` or `--png` |
| `--png` | Render a page to PNG instead of opening the reader |
| `-o`, `--output <OUTPUT>` | Output path, required by `--png` |
| `--width <WIDTH>` | Target pixel width for `--png`, default `1600` |

`--text` without `--page` prints every page as `--- page 1 ---` followed by that page text. With no source, `hoja` exits `1` and prints usage.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | success |
| 1 | runtime error: bad color or style, missing pdfium, unreadable file, reader rejected the request, no source argument |
| 2 | clap usage error: unknown flag, missing required flag such as `--by` |
| 3 | no match: `error` is `no_match` or `no_live_reader` |
| 4 | ambiguous: one phrase matched several times, pass `--occurrence` |

`hoja annot` and `hoja ctl` emit JSON failures on stdout when `--json` is set:

```json
{
  "ok": false,
  "error": "no_match",
  "message": "no match on the page",
  "candidates": [{"page": 1, "text": "closest text on the page"}]
}
```

| `error` | Extra keys |
| --- | --- |
| `error` | none |
| `no_match` | `candidates`: `[{"page", "text"}]`, empty when nothing is close |
| `ambiguous` | `matches`: `[{"occurrence", "page", "quote", "context"}]`, plus `index` when the failure came from a batch item (0-based) |
| `no_live_reader` | none |

## Targets and reader resolution

`hoja annot` commands take an optional `TARGET` positional and resolve it through the same source resolver as the reader:

- explicit `TARGET`: local path, arXiv ID or URL, or remote PDF URL
- `--active`: the active document of the live reader for this directory
- no target and no `--active`: same as `--active`
- `--stack` (`annot ls` only): every document in this repo's stack, from the live reader when one is running, otherwise from `<cache>/hoja/stacks/<key>.json`

`--active` and `--stack` cannot be combined. When no reader matches, the exit code is `3` with `error: "no_live_reader"`.

`hoja ctl` targets a reader instead of a document. Every `ctl` subcommand except `ls` accepts `--pid <PID>` and `--block <BLOCK>`; without them the reader is chosen by the current directory, repo root, and anchor, most recent first.

## Annotation layers

Annotations are stored per document as one JSON file per layer:

```text
~/Library/Application Support/hoja/annotations/   # macOS
~/.local/share/hoja/annotations/                  # Linux

<hash>.json            # human layer, written only by the TUI
<hash>.<slug>.json     # one file per agent layer
<hash>.md              # Markdown export from the drawer
<hash>.lock            # write lock
```

`<hash>` is 16 hex characters derived from the document key. Human marks and agent marks never share a file, so an agent write cannot corrupt or overwrite human work.

`--by <slug>` selects the agent layer and is required on `add`, `apply`, `rm`, `note`, and `clear`:

- lowercase letters, digits, `-`, and `_`, starting with a letter, at most 32 characters
- an `agent:` prefix is stripped, so `--by agent:fx` writes layer `fx`
- `human` is rejected: `CLI cannot write as 'human'; specify an agent name such as --by fx`

`rm` and `note` only touch the caller's own layer, so ids from another layer exit `3` instead of deleting anything.

## `hoja annot ls`

| Flag | Meaning |
| --- | --- |
| `[TARGET]` | Document to inspect |
| `--active` | Active document of the live reader |
| `--stack` | Every document open in this repo's stack |
| `--by <AUTHOR>` | `human`, `agent` (every agent layer), or one agent slug |
| `-p`, `--page <N>` | Only marks on this 1-based page |
| `--json` | Machine readable output |
| `--md` | Markdown export to stdout |

`--json` and `--md` cannot be combined, that exits `1`.

Human output is one line per mark:

```text
fx:1  p1  UL  rose  "scholarly works"
fx:3  p1  HL  amber  "Attention Is All You Need"  note: core claim
```

Tags are `HL`, `UL`, and `NOTE`, sorted by page, then vertical position, then id. When several documents are listed, each group starts with `== <title> ==`. An empty result prints `no annotations matched` on stderr and exits `0`.

`--md` prints a Markdown document:

```markdown
# Annotations: 1706.03762.pdf

## Page 1

- **UL rose** (by fx) > scholarly works
- **HL amber** (by fx) > Attention Is All You Need
```

`--json` for one document:

```json
{
  "doc": "1706.03762.pdf",
  "count": 2,
  "items": []
}
```

`--json` for several documents:

```json
{
  "count": 4,
  "docs": [
    {"doc": "1706.03762.pdf", "count": 2, "items": []},
    {"doc": "deck.pdf", "count": 2, "items": []}
  ]
}
```

## Annotation item schema

Every `items` entry, and every item inside `added`, uses the same shape:

```json
{
  "id": 1,
  "ref": "fx:1",
  "page": 1,
  "kind": "highlight",
  "style": "underline",
  "author": "fx",
  "color": "rose",
  "batch": "study-1",
  "rect": [0.4382, 0.1269, 0.5605, 0.1435],
  "rects": [[0.4382, 0.1269, 0.5605, 0.1435]],
  "quote": "scholarly works",
  "note": "",
  "created_ms": 1795932952758,
  "updated_ms": 1795932952758
}
```

| Key | Meaning |
| --- | --- |
| `id` | Layer-local mark id, `null` when a dry run prints a pending item |
| `ref` | `"<layer>:<id>"`, printable id for `rm` and `note`, `null` for pending items |
| `page` | 1-based page number |
| `kind` | `highlight` or `note` |
| `style` | `highlight` or `underline` |
| `author` | Layer name, `human` or an agent slug |
| `color` | `amber`, `mint`, `sky`, or `rose` |
| `batch` | Batch label passed with `--batch`, or `null` |
| `rect` | Union rect `[x0, y0, x1, y1]` in normalized page space, origin top left |
| `rects` | One rect per text line, empty for point notes and single rects |
| `quote` | Anchored page text, or the text intersecting a `--rect` |
| `note` | Note body, empty string when absent |
| `created_ms`, `updated_ms` | Unix epoch milliseconds, `null` for pending items |

## `hoja annot add`

| Flag | Meaning |
| --- | --- |
| `[TARGET]` | Document to annotate |
| `--active` | Active document of the live reader |
| `--by <AGENT>` | Required agent layer name |
| `--style <STYLE>` | `highlight` (default) or `underline` |
| `--color <COLOR>` | `amber` (default), `mint`, `sky`, or `rose` |
| `--note <TEXT>` | Note body attached to the mark, kind stays `highlight` |
| `--batch <ID>` | Batch label shared by marks from one run |
| `-p`, `--page <N>` | 1-based page, default `1` |
| `--match <PHRASE>` | Exact phrase to mark |
| `--occurrence <K>` | Pick the Kth match when a phrase repeats |
| `--all` | Mark every occurrence of `--match` on the page |
| `--from <PHRASE>` | Start of a span, use with `--to` |
| `--to <PHRASE>` | End of the span, inclusive |
| `--rect <x0,y0,x1,y1>` | Normalized rect for equations and figures without a text layer |
| `--password <PASS>` | Password for an encrypted PDF |
| `--dry-run` | Resolve matches and print marks without writing |
| `--json` | Machine readable output |

Exactly one geometry source is required: `--match`, or `--from` with `--to`, or `--rect`. Passing none exits `1` with `nothing to mark; pass --match, --from with --to, or --rect`. Passing two exits `1` with `--match, --from/--to, and --rect cannot be combined`.

`--all` and `--occurrence` cannot be combined. Without either, a phrase that appears more than once exits `4` with every match and its 1-based `occurrence`, so retry with `--occurrence 2`. A phrase that is absent exits `3` with the closest page text as `candidates`.

`--rect` accepts comma or space separated floats in `0.0..1.0` and records the text intersecting the rect as the quote.

Output with `--json`:

```json
{
  "ok": true,
  "doc": "1706.03762.pdf",
  "layer": "fx",
  "batch": "study-1",
  "dry_run": false,
  "added": [],
  "skipped_duplicates": 0
}
```

`skipped_duplicates` counts marks that already existed in the same layer on the same page with the same style and overlapping geometry. Human output:

```text
added 4 marks to 1706.03762.pdf (layer fx, 0 duplicates skipped)
fx:5  p1  HIGHLIGHT  amber  "Google Brain"
```

`--dry-run` prints `would add N marks` and pending items with `id`, `ref`, `created_ms`, and `updated_ms` set to `null`.

## `hoja annot apply`

Applies a JSON batch atomically. Usage:

```sh
hoja annot apply [TARGET] <FILE_OR_DASH> --by <AGENT>
hoja annot apply <FILE_OR_DASH> --by <AGENT> [--active]
```

With two positionals the first is the target and the second is the batch file. With one positional and no `--active` the positional is the batch file. `-` reads stdin.

| Flag | Meaning |
| --- | --- |
| `[TARGET]` | Document to annotate |
| `[FILE_OR_DASH]` | Batch file path, or `-` for stdin |
| `--active` | Active document of the live reader |
| `--by <AGENT>` | Required agent layer name |
| `--batch <ID>` | Batch label for every applied mark, overrides per-item `batch` |
| `--password <PASS>` | Password for an encrypted PDF |
| `--dry-run` | Validate and resolve every item without writing |
| `--json` | Machine readable output |

Batch input is a JSON array, or an object with an `items` array. Each item mirrors the `add` flags and rejects unknown keys:

```json
[
  {"op": "add", "page": 1, "match": "scholarly works", "color": "rose", "style": "underline"},
  {"op": "note", "page": 1, "match": "Google Brain", "occurrence": 1, "note": "industry lab", "color": "mint"},
  {"op": "add", "page": 3, "from": "scales poorly", "to": "long sequences", "color": "rose", "style": "underline"},
  {"op": "add", "page": 5, "rect": [0.12, 0.30, 0.68, 0.42], "color": "sky", "note": "core equation"}
]
```

| Item key | Meaning |
| --- | --- |
| `op` | `add` (default), `note`, `highlight`, or `underline` |
| `page` | 1-based page, default `1` |
| `match`, `from`, `to`, `rect` | Geometry, same rules as `add` |
| `color`, `style`, `note`, `batch` | Mark attributes |
| `occurrence`, `all` | Disambiguation for `--match` |
| `kind` | `highlight`, `underline`, or `note`, validated for consistency |

`op: "highlight"` and `op: "underline"` force that style, and `op: "note"` requires a non empty `note`. A batch is all or nothing: the first failing item aborts the run, prints the failure with its 0-based `index`, and writes nothing. A successful run prints the same payload as `add`, with the used batch id and `skipped_duplicates`.

## `hoja annot rm`

```sh
hoja annot rm <ID>... --by <AGENT>
hoja annot rm <TARGET> <ID>... --by <AGENT>
```

Ids are positional. The first positional is read as a target when it is not a number and `--active` is not set. Removing ids that are not in the caller's layer exits `3`.

```json
{"ok": true, "doc": "1706.03762.pdf", "layer": "fx", "removed": [6, 7]}
```

## `hoja annot note`

```sh
hoja annot note <ID> <TEXT> --by <AGENT>
hoja annot note <TARGET> <ID> <TEXT> --by <AGENT>
```

Rewrites the note body of one of the caller's marks. Unknown ids exit `3`. Text is the remaining positionals joined by spaces.

```json
{"ok": true, "doc": "1706.03762.pdf", "layer": "fx", "item": {}}
```

## `hoja annot clear`

| Flag | Meaning |
| --- | --- |
| `[TARGET]` | Document to clear |
| `--active` | Active document of the live reader |
| `--by <AGENT>` | One agent slug, or `agent` for every agent layer |
| `--batch <ID>` | Only clear marks from this batch |
| `--json` | Machine readable output |

`--by agent` never touches the human layer, so it is the safe reset for agent work.

```json
{"ok": true, "doc": "1706.03762.pdf", "layers": ["fx"], "batch": null, "removed": 7}
```

Clearing an already empty layer is not an error: `layers` is `[]` and `removed` is `0`.

## `hoja ctl`

Drives a reader through its control socket. The reader is chosen by `--pid`, then `--block`, then the current directory, repo root, and recency.

### `hoja ctl ls [--json]`

Lists live readers. Human output is one line per reader:

```text
87412  hoja  Attention Is All You Need  1 docs  /Users/you/papers
```

No readers prints `no live hoja readers` on stderr and exits `0`. `--json` prints the stable registry payload:

```json
[
  {
    "pid": 87412,
    "socket": "/Users/you/Library/Caches/hoja/run/87412.sock",
    "stack_key": "1f4c9a2b7d3e5f60",
    "stack_name": "papers",
    "repo_root": "/Users/you/papers",
    "cwd": "/Users/you/papers",
    "rex_block": null,
    "anchor_block": null,
    "active_title": "Attention Is All You Need",
    "doc_count": 1,
    "started_ms": 1795932000000,
    "last_focus_ms": 1795932952000
  }
]
```

`anchor_block` is the pane id a Rex split exported through `HOJA_ANCHOR`.

### `hoja ctl status [--pid <PID>] [--block <BLOCK>] [--json]`

Human output:

```text
pid 87412  stack papers  anchor -  1 docs  Attention Is All You Need
```

`--json` prints the reader's status payload unchanged. When no reader matches, exit `3` with `error: "no_live_reader"`.

### `hoja ctl open <TARGET> [--focus] [-p <N>] [--find <PHRASE>] [--by <AUTHOR>]`

Adds a document to the running reader. `--focus` moves focus into the reader pane. `-p`/`--page` selects the initial page, `--find` highlights a phrase after opening, and `--by` records who asked for the open.

### `hoja ctl switch <QUERY>`

Makes a document active. `QUERY` is a 1-based index or a title substring.

### `hoja ctl close [QUERY]`

Closes one document by 1-based index or title substring, or the active document when `QUERY` is omitted.

### `hoja ctl goto --page <N> [--y <FRAC>] [--doc <DOC>]`

Jumps the active document, or `--doc`, to a 1-based page. `--y` is an optional vertical fraction inside the page.

### `hoja ctl peek (--text | --png -o <PATH>)`

Reads the active page without moving the reader. Exactly one of `--text` or `--png` is required, and `--png` requires `-o`. Human mode prints page text for `--text` and `peeked png from reader <pid>` for `--png`.

All `ctl` commands exit `3` when no reader matches and `1` when the reader rejects the request.

## `hoja skills`

| Command | Meaning |
| --- | --- |
| `hoja skills list [--json]` | Non-hidden skills as a table, or `[{"name", "description"}]` |
| `hoja skills get [NAME] [--full] [--all] [--json]` | One skill body, or every non-hidden skill with `--all` |

`--full` appends the reference for that skill, which is how this file is served:

```sh
hoja skills get core --full
```

`--json` prints `{"name", "description", "hidden", "body"}`, plus `"references"` with `--full` when the skill has one. An unknown name exits `1` with the available names. Hidden skills such as the discovery stub never appear in `list` and are still fetchable by name.

Skill content is embedded in the binary. `HOJA_SKILLS_DIR` can point at a directory of `<name>/SKILL.md` files with optional `<name>/references/*.md` to add or override skills at runtime.

## `hoja rex`

| Command | Meaning |
| --- | --- |
| `hoja rex install` | Write the Lua plugin and register it in `~/.config/rex/init.lua`, then reload Rex |
| `hoja rex uninstall` | Remove the registration and the plugin copy |

## `hoja setup` and `hoja doctor`

`hoja setup [--force]` downloads and SHA-256 verifies the pinned libpdfium. `--force` re-downloads even when it is already installed. `hoja doctor` prints Kitty graphics support, detected OSC 10/11 colors, mode 2031 support, the libpdfium path and version, tectonic, and typst.

## Storage

| Path | Contents |
| --- | --- |
| `<data>/hoja/annotations/` | annotation layers, `<hash>.json`, `<hash>.<slug>.json`, `<hash>.md`, locks |
| `<cache>/hoja/lib` | pinned libpdfium |
| `<cache>/hoja/arxiv` | cached arXiv downloads |
| `<cache>/hoja/url` | cached remote PDF downloads |
| `<cache>/hoja/compiled` | compiled `.md` and `.tex` output |
| `<cache>/hoja/handoff` | `region.png`, `selection.md`, `meta.json` bundles |
| `<cache>/hoja/state` | per-document reading position and view state |
| `<cache>/hoja/stacks` | per-repo multi-document stacks, `<key>.json` and `recent.json` |
| `<cache>/hoja/run` | control sockets and the live reader registry |
| `<cache>/hoja/meta` | download metadata |

`<data>` is `~/Library/Application Support` on macOS and `~/.local/share` on Linux. `<cache>` is `~/Library/Caches` on macOS and `~/.cache` on Linux.
