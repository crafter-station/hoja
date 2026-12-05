import { AGENT_SKILL_INSTALL_CMD } from "../site-commands";
import { VERSION } from "../site-copy";
import type { EditorialDoc } from "./types";

export const DOCS_PAGES: Record<string, EditorialDoc> = {
  formats: {
    slug: "formats",
    path: "/docs/formats",
    markdownPath: "/docs/formats.md",
    eyebrow: `Docs · Formats · v${VERSION}`,
    title: "PDFs, arXiv, web articles,",
    titleEmphasis: "EPUB books, and source.",
    metaTitle: "Formats & Inputs",
    description:
      "Open local PDFs, remote PDF URLs, encrypted PDFs, arXiv preprints, web articles via defuddle and Typst, EPUB books, and Typst, LaTeX, or Markdown math in hoja.",
    lead: "Every document type enters the same GPU-scrolled reader with OKLab theme ink, continuous scroll, link hints, cross-stack search, and layered annotations.",
    badges: ["pdfium-render", "Sandboxed Typst", "tectonic", `v${VERSION}`],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Docs", path: "/docs" },
      { name: "Formats", path: "/docs/formats" },
    ],
    prev: { label: "Docs overview", path: "/docs" },
    next: { label: "Citations & Stack", path: "/docs/citations" },
    sections: [
      {
        id: "front-doors",
        kicker: "01 · Front Doors",
        title: "One command per source",
        emphasis: "type.",
        blocks: [
          {
            type: "code",
            label: "open anything",
            code: `hoja document.pdf                       # local PDF, mixed page sizes preserved
hoja 1706.03762                         # arXiv ID, cached locally, resumes page
hoja https://example.com/deck.pdf       # remote PDF validated by %PDF- header
hoja https://example.com/post           # web article -> Markdown -> sandboxed Typst
hoja book.epub                          # EPUB unpacked in memory -> Typst
hoja secret.pdf --password 'hunter2'    # encrypted PDF (or HOJA_PDF_PASSWORD)
hoja notes.typ --watch                  # Typst source, live reload
hoja notes.md --watch                   # Markdown with $...$ and $$...$$ math
hoja paper.tex --watch                  # LaTeX via tectonic`,
          },
          {
            type: "table",
            headers: ["Source", "Engine", "Safeguards & behavior"],
            rows: [
              [
                "Local PDF / arXiv",
                "pdfium-render",
                "Bounded 8-page LRU cache + 3x double-buffered GPU strips; 500-page books stay flat",
              ],
              [
                "Remote PDF URL",
                "pdfium-render",
                "Sniffed by %PDF- magic bytes, 512 MiB cap, query tokens stripped from titles and logs",
              ],
              [
                "Web article URL",
                "defuddle / Rust HTML + Typst",
                "Uses defuddle when on PATH, else built-in pure-Rust extractor; set HOJA_DEFUDDLE=0 to force built-in",
              ],
              [
                "EPUB book",
                "In-memory ZIP + Typst",
                "Rejects zip bombs, zip-slip paths, XML entity expansion, and DRM-protected files before rendering",
              ],
              [
                "Encrypted PDF",
                "pdfium-render",
                "Password read from --password or HOJA_PDF_PASSWORD in memory only; never saved to disk",
              ],
              [
                ".md / .tex / .typ",
                "Typst (cmarker+mitex) / tectonic",
                "Compiles in place on save with --watch without losing your scroll position",
              ],
            ],
          },
        ],
      },
      {
        id: "sandbox",
        kicker: "02 · Sandboxed Typst Pipeline",
        title: "Safe web and EPUB",
        emphasis: "rendering.",
        blocks: [
          {
            type: "p",
            text: "Web articles and EPUB books compile inside a scratch directory with typst --root, with raw Typst injection disabled (raw-typst: false) and math routed through a MiTeX guard. Compiled PDFs cache under ~/Library/Caches/hoja/url and ~/Library/Caches/hoja/epub (or ~/.cache/hoja/ on Linux) alongside a title sidecar so the stack switcher shows readable titles.",
          },
          {
            type: "callout",
            tone: "tip",
            tag: "Optional tools",
            text: "Install typst for web articles, EPUB books, .typ files, and Markdown math; install tectonic for .tex files. Missing compilers only disable those source front doors, never PDF reading. Check status with hoja doctor.",
          },
        ],
      },
      {
        id: "when-not",
        kicker: "03 · Scope",
        title: "When not to use",
        emphasis: "hoja.",
        blocks: [
          {
            type: "p",
            text: "hoja is read-only toward source documents. It intentionally rejects DRM-protected EPUBs and does not fill interactive PDF forms, apply digital signatures, or mutate embedded PDF annotations in place.",
          },
        ],
      },
    ],
  },

  citations: {
    slug: "citations",
    path: "/docs/citations",
    markdownPath: "/docs/citations.md",
    eyebrow: `Docs · Citations & Stack · v${VERSION}`,
    title: "Follow citations and search",
    titleEmphasis: "every open paper.",
    metaTitle: "Citations, Link Hints & Multi-Doc Stack",
    description:
      "Press ; to follow PDF links and plain-text arXiv mentions inside your terminal stack, background-fetch cited papers, and search 20+ open papers with F or hoja ctl search.",
    lead: "Keep twenty papers in one lazy repo stack, follow references without leaving your terminal, and jump straight to any phrase across every open document.",
    badges: [
      "; Link Hints",
      "F Cross-Stack Search",
      "20+ PDFs in ~450 ms",
      `v${VERSION}`,
    ],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Docs", path: "/docs" },
      { name: "Citations & Stack", path: "/docs/citations" },
    ],
    prev: { label: "Formats & Inputs", path: "/docs/formats" },
    next: { label: "Coding Agents", path: "/docs/agents" },
    sections: [
      {
        id: "link-hints",
        kicker: "01 · Link Hints",
        title: "Press ; to jump or",
        emphasis: "queue citations.",
        blocks: [
          {
            type: "p",
            text: "In reading mode, press ; and hoja overlays color-coded, prefix-free hint chips on every visible PDF link AND every plain-text arXiv:YYMM.NNNNN mention in the reference list.",
          },
          {
            type: "table",
            headers: ["Chip color", "Target type", "Behavior"],
            rows: [
              [
                "sky",
                "Internal anchor (outline, equation, footnote)",
                "Jumps inside the current document; Backspace returns",
              ],
              [
                "mint",
                "arXiv paper, remote PDF, or web article",
                "Lowercase a-z opens in place; uppercase A-Z or Shift+Click fetches in a background worker into your stack",
              ],
              [
                "amber",
                "External web page",
                "Opens safely in your system browser (file://, javascript:, data:, and PDF Launch are blocked)",
              ],
            ],
          },
          {
            type: "callout",
            tone: "note",
            tag: "Unseen badge",
            text: "When a background fetch finishes, the status bar flips to an unseen counter (such as 1/2*) so you keep reading without interruption and press ] or b when ready.",
          },
        ],
      },
      {
        id: "stack",
        kicker: "02 · Multi-Document Stack",
        title: "One lazy stack",
        emphasis: "per repository.",
        blocks: [
          {
            type: "code",
            label: "open a multi-paper desk",
            code: "hoja 2305.10601 1706.03762 2005.14165",
          },
          {
            type: "p",
            text: "Opening 20+ PDFs boots in roughly 450 ms because pages rasterize lazily and human paper titles are extracted from PDF metadata or page-1 typography. Each document remembers its own page, zoom, crop, and 2up state.",
          },
          {
            type: "table",
            headers: ["Key", "Action"],
            rows: [
              [
                "b",
                "Document switcher (also opens a new document into the stack)",
              ],
              [
                "[ / ] or H / L",
                "Walk to previous / next document in the stack",
              ],
              ["'", "Swap back to the last document you viewed"],
              [
                "Backspace",
                "Walk jump history back inside a paper and across papers",
              ],
              [
                "F",
                "Search every open document in the stack; Enter jumps to hit",
              ],
              [
                "S",
                "Toggle side-by-side 2up spread on terminals 160+ columns wide",
              ],
              ["B", "Toggle wide sidebar rail (140+ columns, hides below 130)"],
              ["T", "Show annotations across the entire stack"],
              ["x", "Close the current document"],
            ],
          },
        ],
      },
      {
        id: "agent-search",
        kicker: "03 · Agent Stack Search",
        title: "The same index",
        emphasis: "for your agent.",
        blocks: [
          {
            type: "code",
            label: "cross-stack search from the agent pane",
            code: `hoja ctl search "scaled dot-product attention" --limit 20 --json`,
          },
          {
            type: "p",
            text: "The JSON response returns hits containing the 1-based stack index, display title, page number, and text snippet, plus truncated and searched_docs when the stack exceeds one control frame. Empty queries or queries over 200 characters exit 1; --limit clamps to 1..=200.",
          },
        ],
      },
    ],
  },

  agents: {
    slug: "agents",
    path: "/docs/agents",
    markdownPath: "/docs/agents.md",
    eyebrow: `Docs · Coding Agents · v${VERSION}`,
    title: "Read and annotate beside",
    titleEmphasis: "Claude Code, Codex, or fx.",
    metaTitle: "Coding Agents, Skills & Control Plane",
    description:
      "Teach Claude Code, Codex, or fx to read your open page via hoja ctl peek, search every open paper, write isolated color-coded annotations, and receive 2x equation PNG handoffs.",
    lead: "Install the skill once, ask in plain English, and your coding agent drives the live reader through its control socket without ever touching your human highlights.",
    badges: ["npx skills add", "hoja ctl", "hoja annot", "2× OSC 52 Handoff"],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Docs", path: "/docs" },
      { name: "Coding Agents", path: "/docs/agents" },
    ],
    prev: { label: "Citations & Stack", path: "/docs/citations" },
    next: { label: "Obsidian Export", path: "/docs/obsidian" },
    sections: [
      {
        id: "install-skill",
        kicker: "01 · Teach Your Agent",
        title: "Install the skill",
        emphasis: "and embedded playbooks.",
        blocks: [
          {
            type: "code",
            label: "install skill + inspect embedded playbooks",
            code: `${AGENT_SKILL_INSTALL_CMD}

# The installed binary also embeds version-matched playbooks:
hoja skills list
hoja skills get core --full
hoja skills get annotate
hoja skills get rex`,
          },
          {
            type: "p",
            text: "Because the core, annotate, and rex playbooks are compiled into the Rust binary with include_str!, an agent always reads instructions matching the exact flags installed on your machine. Set HOJA_SKILLS_DIR to add or override custom <name>/SKILL.md files.",
          },
        ],
      },
      {
        id: "control-plane",
        kicker: "02 · Live Control Plane",
        title: "Peek, search, and push papers",
        emphasis: "without stealing focus.",
        blocks: [
          {
            type: "code",
            label: "hoja ctl",
            code: `hoja ctl ls --json                           # live readers: pid, stack, anchor, active title
hoja ctl peek --text                         # read visible page without moving reader
hoja ctl peek --png --output /tmp/live.png   # capture visible page for dense math/figures
hoja ctl open 2305.10601                     # push cited paper in background (unseen * badge)
hoja ctl open 1706.03762 --focus --page 3    # focus only when human asked to look now
hoja ctl search "ablation" --limit 20 --json # search every open document in the stack
hoja ctl goto --page 7                       # jump active document`,
          },
          {
            type: "p",
            text: "In Rex, panes opened by hoja rex install export HOJA_ANCHOR so hoja ctl resolves the exact reader paired to your agent pane instead of spawning duplicate splits.",
          },
        ],
      },
      {
        id: "layered-annotations",
        kicker: "03 · Layered Annotations",
        title: "Solid human marks,",
        emphasis: "dashed agent marks.",
        blocks: [
          {
            type: "p",
            text: "Your highlights live in <hash>.json (writable only by the TUI). Every agent writes into its own <hash>.<agent>.json sidecar with --by <slug>. The CLI rejects --by human, so an agent can never edit or delete your notes.",
          },
          {
            type: "table",
            headers: ["Signal", "Color", "Style"],
            rows: [
              [
                "Key contribution, main claim, headline result",
                "amber",
                "highlight",
              ],
              ["Limitation, caveat, threat to validity", "rose", "underline"],
              ["Definition, term introduction, notation", "mint", "highlight"],
              [
                "Equation, algorithm line, code, hyperparameters",
                "sky",
                "highlight",
              ],
            ],
          },
          {
            type: "code",
            label: "atomic study guide batch",
            code: `hoja annot ls --active --by human
hoja annot apply --active - --by fx --batch study-1 <<'JSON'
[
  {"op": "add", "page": 1, "match": "scaled dot-product attention", "color": "mint", "style": "highlight"},
  {"op": "add", "page": 5, "rect": [0.12, 0.30, 0.68, 0.42], "color": "sky", "note": "core equation"}
]
JSON
hoja annot clear --active --by fx   # drop agent layer, human marks stay`,
          },
          {
            type: "callout",
            tone: "note",
            tag: "Exit codes",
            text: "Batches are all-or-nothing (add --dry-run to validate first). Exit 3 means no_match or no_live_reader (with closest page text printed); exit 4 means ambiguous match (retry with --occurrence K or --all).",
          },
        ],
      },
      {
        id: "handoff",
        kicker: "04 · Pixel Region Handoff",
        title: "2× crisp equation crops",
        emphasis: "over OSC 52.",
        blocks: [
          {
            type: "p",
            text: "Drag a SNIP box over any equation or figure (or press y / @ to hand off the visible viewport). hoja renders the crop at 2x density in crisp paper ink (capped at 3600 px full-page width), writes region.png, selection.md, and meta.json under ~/.cache/hoja/handoff/<timestamp>-p<N>/, and copies the path via OSC 52 and pbcopy.",
          },
        ],
      },
    ],
  },

  obsidian: {
    slug: "obsidian",
    path: "/docs/obsidian",
    markdownPath: "/docs/obsidian.md",
    eyebrow: `Docs · Obsidian · v${VERSION}`,
    title: "Export highlights into",
    titleEmphasis: "Obsidian literature notes.",
    metaTitle: "Obsidian Literature Note Export",
    description:
      "Turn human and agent PDF highlights into a single Obsidian Markdown literature note with YAML frontmatter, page-grouped quotes, safe escaping, and atomic 0600 writes.",
    lead: "Close the research loop. Keep the agent marks worth keeping with k, then export one clean Markdown note straight into your Obsidian vault.",
    badges: [
      "YAML Frontmatter",
      "0600 Atomic Write",
      "--include-agent",
      `v${VERSION}`,
    ],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Docs", path: "/docs" },
      { name: "Obsidian Export", path: "/docs/obsidian" },
    ],
    prev: { label: "Coding Agents", path: "/docs/agents" },
    next: { label: "Live Watch", path: "/docs/watch" },
    sections: [
      {
        id: "export-commands",
        kicker: "01 · Export",
        title: "One command to",
        emphasis: "write the note.",
        blocks: [
          {
            type: "code",
            label: "obsidian export",
            code: `hoja annot export --active --obsidian --output /path/to/vault/papers/attention.md
hoja annot export --active --obsidian --include-agent --output /path/to/vault/papers/attention.md
hoja annot export 1706.03762 --obsidian --json   # markdown plus structured summary`,
          },
          {
            type: "list",
            items: [
              {
                lead: "Human layer by default",
                text: "Only your own highlights and notes are exported unless you pass --include-agent, which appends agent layers under their own heading.",
              },
              {
                lead: "Obsidian-safe escaping",
                text: "Brackets, pipes, and hash symbols inside extracted quotes are escaped so they never accidentally create broken wikilinks, tables, or tags.",
              },
              {
                lead: "Safe atomic writes",
                text: "-o writes via a temporary file with mode 0600, refuses symlinks or directories, and never overwrites an existing note unless you pass --force.",
              },
            ],
          },
        ],
      },
      {
        id: "example-output",
        kicker: "02 · Output Shape",
        title: "What lands in",
        emphasis: "your vault.",
        blocks: [
          {
            type: "code",
            label: "papers/attention.md",
            lang: "markdown",
            code: `---
title: "Attention Is All You Need"
doc_key: "1706.03762"
exported: "2026-11-30"
---

# Attention Is All You Need

## Page 1

> The dominant sequence transduction models are based on complex recurrent or convolutional neural networks.

- Note: core motivation for dispensing with recurrence.

## Agent Notes (fx)

### Page 3

> scaled dot-product attention (mint)

- Note: scaling by 1/sqrt(d_k) prevents softmax saturation for large d_k.`,
          },
        ],
      },
      {
        id: "portable-sync",
        kicker: "03 · Portable Storage",
        title: "Sync annotations with",
        emphasis: "HOJA_DATA_DIR.",
        blocks: [
          {
            type: "code",
            label: "sync annotations, state, and stacks",
            code: "export HOJA_DATA_DIR=/Users/you/hoja-data   # absolute path, no ~ or .., mode 0700",
          },
          {
            type: "p",
            text: "Setting HOJA_DATA_DIR moves annotations/, state/, and stacks/ together into one private 0700 directory for dotfiles, git, or iCloud sync. Control sockets remain in the local cache because Unix domain socket paths are length limited.",
          },
        ],
      },
    ],
  },

  watch: {
    slug: "watch",
    path: "/docs/watch",
    markdownPath: "/docs/watch.md",
    eyebrow: `Docs · Live Authoring · v${VERSION}`,
    title: "Live Markdown, LaTeX,",
    titleEmphasis: "and Typst without losing scroll.",
    metaTitle: "Live Markdown, LaTeX & Typst Watch",
    description:
      "Live-compile Markdown with LaTeX math via Typst (~100 ms warm), TeX via tectonic, and Typst via typst compile --root while keeping your scroll position pinned.",
    lead: "Write equations in one split (or let your coding agent edit them) and inspect the real typeset output beside you with zero jump back to page one.",
    badges: [
      "~100 ms Warm Markdown",
      "tectonic",
      "typst --root",
      `v${VERSION}`,
    ],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Docs", path: "/docs" },
      { name: "Live Watch", path: "/docs/watch" },
    ],
    prev: { label: "Obsidian Export", path: "/docs/obsidian" },
    next: { label: "tmux & Graphics", path: "/docs/tmux" },
    sections: [
      {
        id: "watch-commands",
        kicker: "01 · Watch Pipelines",
        title: "Four live-reload",
        emphasis: "modes.",
        blocks: [
          {
            type: "code",
            label: "watch local files",
            code: `hoja notes.md --watch      # Typst + cmarker + mitex (~100 ms warm)
hoja paper.tex --watch     # LaTeX via tectonic (incremental)
hoja notes.typ --watch     # Typst compile --root on save
hoja document.pdf --watch  # Immediate reload of an external PDF build`,
          },
          {
            type: "table",
            headers: ["File type", "Compiler", "Notes"],
            rows: [
              [
                ".md with $...$ / $$...$$",
                "typst + cmarker + mitex",
                "Renders New Computer Modern math in ~100 ms warm; ideal for study derivations",
              ],
              [
                ".tex",
                "tectonic",
                "Incremental TeX builds; scroll position stays intact across reloads",
              ],
              [
                ".typ",
                "typst compile --root",
                "Compiles directly against project root so relative images and imports resolve",
              ],
              [
                ".pdf",
                "None (direct reload)",
                "Pairs cleanly with make, latexmk, or custom build scripts",
              ],
            ],
          },
        ],
      },
      {
        id: "doctor-check",
        kicker: "02 · Prerequisites",
        title: "Verify compilers with",
        emphasis: "hoja doctor.",
        blocks: [
          {
            type: "code",
            label: "check typst and tectonic",
            code: "hoja doctor",
          },
          {
            type: "p",
            text: "hoja doctor prints exact versions for typst and tectonic on your PATH. In Rex, the Cmd+Shift+P palette includes Hoja: Watch File (Live LaTeX / Markdown) to open a live watch split beside your editor.",
          },
        ],
      },
    ],
  },

  tmux: {
    slug: "tmux",
    path: "/docs/tmux",
    markdownPath: "/docs/tmux.md",
    eyebrow: `Docs · tmux & Graphics · v${VERSION}`,
    title: "Kitty Graphics inside",
    titleEmphasis: "tmux without blank frames.",
    metaTitle: "tmux Kitty Graphics Passthrough Guide",
    description:
      "How hoja wraps Kitty Graphics Protocol frames inside tmux automatically, how to enable allow-passthrough on, and how to diagnose graphics with hoja doctor.",
    lead: "Inside tmux, terminal graphics frames are dropped unless passthrough is enabled. hoja handles APC wrapping automatically and tells you the exact tmux flag if frames are blocked.",
    badges: [
      "Kitty Graphics",
      "tmux passthrough",
      "hoja doctor",
      `v${VERSION}`,
    ],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Docs", path: "/docs" },
      { name: "tmux & Graphics", path: "/docs/tmux" },
    ],
    prev: { label: "Live Watch", path: "/docs/watch" },
    next: { label: "CLI & Controls", path: "/docs/cli" },
    sections: [
      {
        id: "fix",
        kicker: "01 · The One-Line Fix",
        title: "Enable tmux",
        emphasis: "allow-passthrough.",
        blocks: [
          {
            type: "code",
            label: "enable passthrough for the current server and ~/.tmux.conf",
            code: `# Apply immediately to a running tmux server:
tmux set -g allow-passthrough on

# Persist in ~/.tmux.conf:
set -g allow-passthrough on`,
          },
          {
            type: "p",
            text: "When TMUX is set in the environment, hoja automatically wraps every Kitty Graphics Protocol frame in the \\x1bPtmux;... APC passthrough sequence. If frames still come out blank, tmux itself is filtering passthrough sequences until allow-passthrough is enabled.",
          },
        ],
      },
      {
        id: "diagnose",
        kicker: "02 · Diagnostics",
        title: "Check every layer with",
        emphasis: "hoja doctor.",
        blocks: [
          {
            type: "code",
            label: "run inside your real terminal pane",
            code: "hoja doctor",
          },
          {
            type: "list",
            items: [
              {
                lead: "kitty graphics row",
                text: "Confirms your outer terminal (Ghostty or Rex) answered the Kitty graphics probe.",
              },
              {
                lead: "tmux row",
                text: "Reports whether TMUX is active and checks the live allow-passthrough setting.",
              },
              {
                lead: "theme (osc) row",
                text: "Shows the detected OSC 10/11 background and foreground colors driving OKLab recoloring.",
              },
              {
                lead: "Live transport HUD",
                text: "Run hoja paper.pdf --perf (or press D inside the reader) to see live FPS, frame time, and Kitty transport tag (gpu, shm, tmp, or dir).",
              },
            ],
          },
        ],
      },
    ],
  },

  cli: {
    slug: "cli",
    path: "/docs/cli",
    markdownPath: "/docs/cli.md",
    eyebrow: `Docs · Reference · v${VERSION}`,
    title: "Complete CLI, keys,",
    titleEmphasis: "and security reference.",
    metaTitle: "CLI Flags, Exit Codes & Controls Reference",
    description:
      "Every hoja CLI flag, subcommand (diagram, annot, ctl, skills, rex, setup, doctor), exit code (0 to 4), keyboard shortcut, and file security guarantee in v0.2.2.",
    lead: "Every flag, subcommand, exit code, keyboard shortcut, and storage path shipped in hoja v0.2.2.",
    badges: [
      "Exit codes 0–4",
      "Dvorak-friendly keys",
      "0600 / 0700 storage",
      `v${VERSION}`,
    ],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Docs", path: "/docs" },
      { name: "CLI & Controls", path: "/docs/cli" },
    ],
    prev: { label: "tmux & Graphics", path: "/docs/tmux" },
    next: { label: "Troubleshooting", path: "/docs/troubleshooting" },
    sections: [
      {
        id: "root-flags",
        kicker: "01 · Root CLI",
        title: "Flags and",
        emphasis: "exit codes.",
        blocks: [
          {
            type: "table",
            headers: ["Flag", "Meaning"],
            rows: [
              [
                "[SOURCE]...",
                "PDF, .tex, .md, .typ, .mmd, .dot, .epub path, http(s) PDF/article URL, or arXiv ID/URL",
              ],
              [
                "--paper",
                "Start in original paper colors instead of OKLab terminal theme",
              ],
              [
                "-w, --watch",
                "Watch local .tex, .md, .typ, .mmd, .dot, or .pdf for changes and reload live",
              ],
              [
                "--password <PASS>",
                "Password for encrypted PDFs (falls back to HOJA_PDF_PASSWORD)",
              ],
              [
                "--text",
                "Extract text headlessly to stdout (all pages or -p N)",
              ],
              [
                "--png",
                "Render a page to PNG headlessly (-p N -o PATH --width 1600)",
              ],
              [
                "--perf",
                "Show live FPS, frame time, and Kitty transport HUD in status bar",
              ],
            ],
          },
          {
            type: "table",
            headers: ["Exit code", "Meaning"],
            rows: [
              ["0", "Success"],
              [
                "1",
                "Runtime error (bad color/style, missing libpdfium, unreadable file, invalid HOJA_DATA_DIR, no source)",
              ],
              ["2", "Clap usage error (unknown flag or missing required flag)"],
              ["3", "no_match or no_live_reader"],
              ["4", "ambiguous match (retry with --occurrence K or --all)"],
            ],
          },
        ],
      },
      {
        id: "subcommands",
        kicker: "02 · Subcommands",
        title: "annot, ctl, skills,",
        emphasis: "and rex.",
        blocks: [
          {
            type: "table",
            headers: ["Command", "Key flags & purpose"],
            rows: [
              [
                "hoja annot ls",
                "--by human|agent|<slug>, -p, --stack, --json, --md",
              ],
              [
                "hoja annot add",
                "--by, --match / --from+--to / --rect, -p, --color, --style, --note, --occurrence, --all, --dry-run",
              ],
              [
                "hoja annot apply",
                "FILE or -, --by, --batch, --dry-run, --json (atomic batch)",
              ],
              [
                "hoja annot rm / note",
                "ID..., --by (caller's own layer only; rejects human)",
              ],
              [
                "hoja annot clear",
                "--by <slug> or --by agent, --batch (never touches human)",
              ],
              [
                "hoja annot export",
                "--obsidian, -o, --include-agent, --force, --json",
              ],
              ["hoja ctl ls / status", "--pid, --block, --json"],
              ["hoja ctl open", "TARGET, --focus, -p, --find, --by"],
              ["hoja ctl switch / close", "1-based index or title substring"],
              ["hoja ctl goto", "--page, --y, --doc"],
              ["hoja ctl peek", "--text or --png -o <PATH>"],
              ["hoja ctl search", "QUERY, --limit 1..=200, --json"],
              ["hoja skills list / get", "core [--full], annotate, rex"],
              [
                "hoja rex install / uninstall",
                "Install or remove Rex Cmd+Shift+P Lua plugin",
              ],
            ],
          },
        ],
      },
      {
        id: "storage-security",
        kicker: "03 · Privacy & Security",
        title: "Local-only storage",
        emphasis: "with 0600 permissions.",
        blocks: [
          {
            type: "list",
            items: [
              {
                lead: "Private files",
                text: "Annotations, exports, caches, and handoff bundles write as 0600; runtime, stack, and handoff directories write as 0700.",
              },
              {
                lead: "Multi-process locking",
                text: "Annotation writes acquire an exclusive flock on <hash>.lock and rename atomically so the reader and agent panes never interleave partial JSON.",
              },
              {
                lead: "No telemetry or stored secrets",
                text: "Local reading never touches the network; PDF passwords stay in memory; remote URL query strings and credentials are stripped before saving titles or logs.",
              },
            ],
          },
        ],
      },
    ],
  },

  troubleshooting: {
    slug: "troubleshooting",
    path: "/docs/troubleshooting",
    markdownPath: "/docs/troubleshooting.md",
    eyebrow: `Docs · Troubleshooting · v${VERSION}`,
    title: "Fix common",
    titleEmphasis: "errors fast.",
    metaTitle: "Troubleshooting Guide",
    description:
      "Exact fixes for libpdfium setup, blank frames in tmux, OSC 10/11 theme colors, Typst and tectonic compilers, DRM EPUB errors, HOJA_DATA_DIR, and exit codes 3 and 4.",
    lead: "Every known symptom mapped to its exact diagnostic command and fix from hoja v0.2.2.",
    badges: ["hoja doctor", "Exit 3 & 4", "tmux", `v${VERSION}`],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Docs", path: "/docs" },
      { name: "Troubleshooting", path: "/docs/troubleshooting" },
    ],
    prev: { label: "CLI & Controls", path: "/docs/cli" },
    next: {
      label: "Study Guide Playbook",
      path: "/docs/playbooks/study-guide-from-a-paper",
    },
    sections: [
      {
        id: "symptom-table",
        kicker: "01 · Symptom -> Fix",
        title: "Every error",
        emphasis: "and its fix.",
        blocks: [
          {
            type: "table",
            headers: ["Symptom", "Cause & exact fix"],
            rows: [
              [
                "libpdfium not found",
                "Run hoja setup once (Homebrew bundles it; cargo install and shell installer fetch it via setup).",
              ],
              [
                "Blank, blurry, or garbled pages",
                "Run hoja doctor inside your terminal pane, check the Kitty graphics row, or retry with --paper.",
              ],
              [
                "Graphics blank inside tmux",
                "Run tmux set -g allow-passthrough on and re-check hoja doctor.",
              ],
              [
                "Wrong theme colors",
                "Check the theme (osc) row in hoja doctor for OSC 10/11 replies; press p to toggle paper ink.",
              ],
              [
                ".md math or .typ fails to render",
                "Install typst and verify it appears on PATH in hoja doctor.",
              ],
              [
                ".tex does not compile",
                "Install tectonic and verify it appears on PATH in hoja doctor.",
              ],
              [
                "Web article opens empty",
                "Install typst; retry with HOJA_DEFUDDLE=0 to force the built-in Rust HTML extractor.",
              ],
              [
                "EPUB fails to open",
                "DRM-protected EPUBs and hostile zip-bomb/zip-slip archives are rejected by design.",
              ],
              [
                "HOJA_DATA_DIR error",
                "Pass an absolute path with no ~ and no .., owned by you, with chmod 700.",
              ],
              [
                "hoja ctl reports no_live_reader (exit 3)",
                "Open a document in a Ghostty or Rex pane first (e.g. hoja 1706.03762), or target with --pid / --block.",
              ],
              [
                "hoja annot exits 3 (no_match)",
                "Re-read the exact page text via hoja <doc> --text -p N and copy the verbatim phrase.",
              ],
              [
                "hoja annot exits 4 (ambiguous)",
                "Pass --occurrence K for the 1-based match index, a longer phrase, or --all.",
              ],
            ],
          },
        ],
      },
    ],
  },
};
