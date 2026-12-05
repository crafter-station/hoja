import { LAST_MODIFIED, VERSION } from "../site-copy";
import type { EditorialDoc } from "./types";

export const COMPARE_DOC: EditorialDoc = {
  slug: "compare",
  path: "/compare",
  markdownPath: "/compare.md",
  eyebrow: `Comparison · Verified ${LAST_MODIFIED} · v${VERSION}`,
  title: "How hoja compares,",
  titleEmphasis: "honestly.",
  metaTitle: "Compare hoja vs tdf, fancy-cat, zathura, Preview & pdftotext",
  description:
    "An honest technical comparison of hoja against tdf, fancy-cat, zathura, macOS Preview/Skim, and pdftotext for terminal reading and coding agents, including where each alternative wins.",
  lead: "Every reader makes explicit tradeoffs. Here is where hoja shines, where MIT + pdfium-render differs from AGPL MuPDF, and where another tool is still the better choice.",
  badges: ["MIT License", "pdfium-render", "Honest Tradeoffs", `v${VERSION}`],
  breadcrumbs: [
    { name: "hoja", path: "/" },
    { name: "Compare", path: "/compare" },
  ],
  prev: { label: "Docs", path: "/docs" },
  next: { label: "OKLab Ink Transfer", path: "/engineering/oklab" },
  sections: [
    {
      id: "matrix",
      kicker: "01 · Feature & License Matrix",
      title: "Side-by-side",
      emphasis: "overview.",
      blocks: [
        {
          type: "table",
          headers: [
            "Tool",
            "License & PDF engine",
            "Theme dark mode",
            "Inputs",
            "Agent control & annotations",
          ],
          rows: [
            [
              "hoja",
              "MIT (pdfium-render, Apache/BSD)",
              "64³ OKLab LUT (keeps plot hues, masks photos, skips dark slides)",
              "PDF, remote PDF, encrypted PDF, arXiv, web articles, EPUB, .typ, .tex, .md",
              "Live ctl socket (peek/open/search), isolated human + agent JSON layers, 2× OSC 52 handoff, Obsidian export, embedded skills",
            ],
            [
              "tdf",
              "AGPL-3.0 (MuPDF)",
              "Invert / terminal tint",
              "PDF",
              "None (viewer only)",
            ],
            [
              "fancy-cat",
              "AGPL-3.0 (MuPDF)",
              "Theme tint / invert",
              "PDF",
              "None (viewer only)",
            ],
            [
              "zathura",
              "zlib (Poppler / MuPDF plugin)",
              "Recolor (separate X11/Wayland GUI window)",
              "PDF, PS, DjVu, EPUB via plugins",
              "No agent control plane or layered agent sidecars; SyncTeX support",
            ],
            [
              "Preview / Skim",
              "Proprietary (macOS) / BSD (Skim)",
              "Original paper or system dark inversion",
              "PDF (macOS GUI)",
              "In-PDF annotations and form filling, no terminal split or agent control socket",
            ],
            [
              "pdftotext / PDF-to-Markdown",
              "GPL (Poppler) / varies",
              "Plain text in terminal",
              "PDF text layer only",
              "Fast text dump, but drops fraction bars, matrices, subscripts, and figures",
            ],
          ],
        },
        {
          type: "callout",
          tone: "note",
          tag: "Verification date",
          text: `Comparison checked against public project licensing and shipped features as of ${LAST_MODIFIED}. Tell us on GitHub if any tool has changed its license or added agent control.`,
        },
      ],
    },
    {
      id: "where-others-win",
      kicker: "02 · When to Pick Another Tool",
      title: "Where competitors",
      emphasis: "still win.",
      blocks: [
        {
          type: "cards",
          items: [
            {
              label: "Pick zathura if...",
              tag: "Linux GUI",
              body: "You run Linux on X11 or Wayland without a Kitty-graphics terminal, want SyncTeX inverse search in a standalone tiling window, or need DjVu/PostScript support.",
            },
            {
              label: "Pick Preview or Skim if...",
              tag: "PDF editing",
              body: "You need interactive PDF form filling, digital signatures, or writing annotations directly back into the PDF file stream (hoja is strictly read-only toward PDFs and stores highlights as local JSON).",
            },
            {
              label: "Pick pdftotext / ripgrep if...",
              tag: "Batch corpus",
              body: "You want to grep thousands of PDFs in a batch shell pipeline where visual typography and equations do not matter.",
            },
            {
              label: "Pick hoja if...",
              tag: "Agent desk",
              body: "You read dense math/ML papers, technical books, or web articles beside Claude Code, Codex, or fx in Ghostty or Rex, want color-accurate dark mode, MIT licensing, ; citations, cross-stack search, layered agent study guides, and Obsidian export.",
            },
          ],
        },
      ],
    },
  ],
};

export const OKLAB_DOC: EditorialDoc = {
  slug: "oklab",
  path: "/engineering/oklab",
  markdownPath: "/engineering/oklab.md",
  eyebrow: `Engineering · src/recolor.rs · v${VERSION}`,
  title: "Dark mode PDFs without",
  titleEmphasis: "inverting colors.",
  metaTitle: "Dark Mode PDF Without Inverting Colors: 64³ OKLab Ink Transfer",
  description:
    "Deep dive into hoja's src/recolor.rs: OSC 10/11 theme detection, border-ring PageTone classification, 64^3 OKLab perceptual lightness transfer LUT, chroma gating, binary gamut clamping, and raster photo masking.",
  lead: "Naive RGB inversion turns crimson attention plots into electric cyan and turns embedded photographs into negatives. Here is the exact perceptual pipeline hoja runs in ~2.1 ms per page.",
  badges: ["src/recolor.rs", "64³ OKLab LUT", "Chroma Gate", "Photo Masking"],
  breadcrumbs: [
    { name: "hoja", path: "/" },
    { name: "Engineering", path: "/engineering/oklab" },
    { name: "OKLab Ink Transfer", path: "/engineering/oklab" },
  ],
  prev: { label: "Compare", path: "/compare" },
  next: { label: "Changelog", path: "/changelog" },
  sections: [
    {
      id: "why-inversion-fails",
      kicker: "01 · The Problem",
      title: "Why RGB inversion",
      emphasis: "breaks technical papers.",
      blocks: [
        {
          type: "p",
          text: "A typical ML paper mixes four visual layers on the same page: neutral white paper, black New Computer Modern text, colored vector plots (Seaborn, matplotlib, TikZ), and embedded photographic rasters. Flipping (1 - R, 1 - G, 1 - B) fixes the paper background at the cost of rotating every plot hue by 180 degrees and ruining dark slide decks.",
        },
      ],
    },
    {
      id: "page-classification",
      kicker: "02 · Page Classification",
      title: "Step 1: Leave dark",
      emphasis: "and chromatic slides untouched.",
      blocks: [
        {
          type: "p",
          text: "Before recoloring a single pixel, analyze_page in src/recolor.rs samples the outer border ring into a 12-bit RGB histogram (4096 buckets) to find the dominant page background and measures coverage across the page. It classifies every page into one of five PageTone variants:",
        },
        {
          type: "table",
          headers: ["PageTone", "Detection rule (src/recolor.rs)", "Action"],
          rows: [
            [
              "LightPaper",
              "High background coverage, neutral high-lightness background",
              "Apply OKLab transfer LUT and per-page auto-crop",
            ],
            [
              "Dark",
              "lab.l < 0.45 on dominant border background",
              "Skip recoloring and auto-crop (keeps dark slide decks pristine)",
            ],
            [
              "Chromatic",
              "Saturated colored slide or cover background",
              "Keep original hue and full-bleed geometry",
            ],
            [
              "Busy",
              "coverage < 0.30 (dense full-bleed art or magazine page)",
              "Keep uncropped and unrecolored",
            ],
            [
              "MidGray",
              "Mid-tone backdrop",
              "Handled conservatively to preserve contrast",
            ],
          ],
        },
      ],
    },
    {
      id: "oklab-transfer",
      kicker: "03 · Perceptual Transfer",
      title: "Step 2: 64³ OKLab LUT",
      emphasis: "with chroma gate.",
      blocks: [
        {
          type: "p",
          text: "hoja queries your terminal's real background (bg) and foreground (fg) via OSC 10/11 and maps neutral luminance along the perceptual OKLab L axis using Björn Ottosson's sRGB <-> linear <-> OKLab matrices:",
        },
        {
          type: "code",
          label:
            "perceptual lightness transfer + chroma gate (src/recolor.rs & oklab-shader.ts)",
          lang: "glsl",
          code: `// 1. Neutral paper-to-ink transfer coordinate
float t = clamp((paper_l - lab.x) / max(paper_l - ink_l, 0.05), 0.0, 1.0);

// 2. Smooth chroma gate: neutral text follows fg/bg; colored plots keep (a, b) hue
float chroma = length(lab.yz);
float w = smoothstep(0.03, 0.08, chroma);

// 3. Target OKLab lightness blends into terminal glass, clamped via 8-step binary sRGB gamut search`,
        },
        {
          type: "list",
          items: [
            {
              lead: "Hue preservation (ΔH = 0°)",
              text: "Chromatic vector lines retain their OKLab (a, b) direction through smoothstep(0.03, 0.08, hypot(a, b)), so red curves stay red and blue curves stay blue on dark terminal glass.",
            },
            {
              lead: "8-step binary gamut clamp",
              text: "When shifting lightness pushes a vivid color outside the sRGB cube, an 8-step binary chroma search scales chroma inward along constant hue instead of clipping channels unevenly.",
            },
            {
              lead: "Cached 64³ LUT (~2.1 ms warm)",
              text: "Instead of running cube-roots per pixel across millions of pixels, hoja precomputes a 64x64x64 trilinear lookup table per terminal theme so recoloring a full page takes roughly 2.1 ms.",
            },
          ],
        },
      ],
    },
    {
      id: "photo-masking",
      kicker: "04 · Raster Photo Masking",
      title: "Step 3: Keep photographs",
      emphasis: "natural.",
      blocks: [
        {
          type: "p",
          text: "hoja inspects PDF image objects (respecting XObjectForm transforms and clip paths) and masks embedded raster photos occupying under 75% of the page area so portraits, microscopy figures, and renders stay in original color. Full-page scanned book pages (>= 75% area) are NOT masked, so scanned textbooks still recolor cleanly into dark mode.",
        },
        {
          type: "callout",
          tone: "tip",
          tag: "Live proof",
          text: "The interactive wipe on the hoja home page runs this exact GLSL port of src/recolor.rs live in WebGL2 over a Typst-compiled specimen with colored plots and a masked optical raster.",
        },
      ],
    },
  ],
};

export const CHANGELOG_DOC: EditorialDoc = {
  slug: "changelog",
  path: "/changelog",
  markdownPath: "/changelog.md",
  eyebrow: `Releases · v0.1.0 → v${VERSION}`,
  title: "What shipped in",
  titleEmphasis: "hoja.",
  metaTitle: `Changelog: What's New in hoja v${VERSION}`,
  description:
    "Verified release notes for hoja v0.2.3, v0.2.2, v0.2.1, v0.2.0, and v0.1.0 covering zero-layout-shift Rex panes, GUI PATH resolution, Mermaid and Graphviz diagrams, Rex Quick Look preview, link hints, web articles, EPUB, Typst, cross-stack search, layered agent annotations, Obsidian export, and GPU scrolling.",
  lead: "Every milestone shipped in the single MIT-licensed Rust binary, verified directly against the repository history.",
  badges: ["MIT", "Rust", `Latest v${VERSION}`],
  breadcrumbs: [
    { name: "hoja", path: "/" },
    { name: "Changelog", path: "/changelog" },
  ],
  prev: { label: "OKLab Ink Transfer", path: "/engineering/oklab" },
  next: { label: "About & FAQ", path: "/about" },
  sections: [
    {
      id: "v0-2-3",
      kicker: "v0.2.3 · Latest",
      title: "Zero-shift Rex launch",
      emphasis: "and GUI PATH discovery.",
      blocks: [
        {
          type: "list",
          items: [
            {
              lead: "Zero 80x24 layout shift in Rex splits and floats",
              text: "Pre-sizes newly spawned Rex blocks via com.superlogical.terminal.resize using the source pane's cell metrics, settles placeholder 80x24 PTYs on startup, and detects pixel-metric changes in the main reader loop.",
            },
            {
              lead: "Automatic Homebrew / user bin fallback for GUI panes",
              text: "Resolves typst, tectonic, tmux, defuddle, and clipboard helpers from PATH and standard user/Homebrew directories (/opt/homebrew/bin, /usr/local/bin, ~/.cargo/bin, ~/.local/bin) so non-interactive Rex panes always find them.",
            },
          ],
        },
      ],
    },
    {
      id: "v0-2-2",
      kicker: "v0.2.2",
      title: "Mermaid & Graphviz diagrams,",
      emphasis: "and Rex Quick Look.",
      blocks: [
        {
          type: "list",
          items: [
            {
              lead: "Native Mermaid & Graphviz rendering",
              text: "Renders Mermaid (.mmd/.mermaid and fenced blocks via @preview/merman:0.6.0 WASM) and Graphviz DOT (.dot/.gv via @preview/diagraph:0.3.8 with math-mode: text) on demand in standalone files, Markdown RFCs, and web articles, with column-wrapped sequence diagrams and high-contrast Silver Point theming.",
            },
            {
              lead: "hoja diagram CLI (scan, stage, open)",
              text: "Extracts newest-first Mermaid and Graphviz diagrams from terminal scrollback (fx box-drawing rules, Markdown fences, bare headers) or clipboard, stages private 0600 content-addressed files, and opens directly in hoja.",
            },
            {
              lead: "Rex Quick Look & split diagram actions",
              text: "Adds Hoja: Preview Diagram (centered 88% floating layer with q dismiss and multipage blob_read tail capture), Hoja: Open Diagram in Split (reusing HOJA_ANCHOR), and Hoja: Preview Diagram from Clipboard.",
            },
          ],
        },
      ],
    },
    {
      id: "v0-2-1",
      kicker: "v0.2.1",
      title: "Citations, web/EPUB/Typst,",
      emphasis: "and cross-stack search.",
      blocks: [
        {
          type: "list",
          items: [
            {
              lead: "Link hints on ;",
              text: "Labels visible PDF links and plain-text arXiv:YYMM.NNNNN mentions with sky/mint/amber chips. Lowercase a-z opens in place; uppercase A-Z, Shift+Click, or Alt+Click fetches into your stack in the background with an unseen 1/2* counter and cross-doc Backspace history.",
            },
            {
              lead: "Seamless web articles, EPUB, and Typst",
              text: "Open http(s) HTML articles via defuddle (or built-in pure-Rust extractor) + sandboxed Typst, unpack DRM-free EPUB books defensively in memory, and live-watch .typ files with typst compile --root.",
            },
            {
              lead: "Cross-stack search (F & hoja ctl search)",
              text: "Search every open document in your stack from the TUI (F) or from an agent pane (hoja ctl search <query> --limit N --json).",
            },
            {
              lead: "Obsidian literature note export",
              text: "hoja annot export --obsidian [--include-agent] -o note.md generates YAML-frontmatter Markdown notes with Obsidian-safe escaping and atomic 0600 writes.",
            },
            {
              lead: "Terminal ergonomics & portable storage",
              text: "Automatic tmux Kitty graphics passthrough, 2up spread (S on 160+ col terminals), burst repeat coalescing, and portable HOJA_DATA_DIR.",
            },
          ],
        },
      ],
    },
    {
      id: "v0-2-0",
      kicker: "v0.2.0",
      title: "Multi-doc stack, agent layers,",
      emphasis: "and 100+ FPS GPU scroll.",
      blocks: [
        {
          type: "list",
          items: [
            {
              lead: "Bidirectional agent annotations",
              text: "Isolated <hash>.<agent>.json sidecars via hoja annot add/apply/ls/clear/rm/note with dashed agent underlines, hollow badges, k promotion, and deterministic exit codes 3 and 4.",
            },
            {
              lead: "Live control plane (hoja ctl)",
              text: "Per-reader Unix control socket supporting open, switch, close, goto, peek (--text/--png), and status with HOJA_ANCHOR pairing in Rex.",
            },
            {
              lead: "Virtualized 100+ FPS GPU scroll",
              text: "StripLayout point geometry, bounded 8-page LRU PageCache, double-buffered 3x GPU strips slid with Kitty a=p crops in ~0.05 ms/frame, and D / --perf HUD.",
            },
            {
              lead: "Embedded agent skills",
              text: "core, annotate, and rex playbooks compiled into the binary via include_str! and exposed via hoja skills list / get.",
            },
          ],
        },
      ],
    },
    {
      id: "v0-1-0",
      kicker: "v0.1.0",
      title: "Initial release:",
      emphasis: "pixels over terminal glass.",
      blocks: [
        {
          type: "list",
          items: [
            {
              lead: "Any PDF & arXiv reader",
              text: "pdfium-render over Kitty Graphics Protocol, continuous vertical scroll, per-page auto-crop, and encrypted PDF support.",
            },
            {
              lead: "64³ OKLab perceptual recoloring",
              text: "OSC 10/11 terminal theme detection with plot hue preservation, raster photo masking, and dark slide detection.",
            },
            {
              lead: "2× equation handoff & live watch",
              text: "SNIP region crop over OSC 52 + pbcopy, local human highlights/notes, and --watch for Markdown math (Typst + MiTeX) and LaTeX (tectonic).",
            },
          ],
        },
      ],
    },
  ],
};
