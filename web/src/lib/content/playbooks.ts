import { AGENT_SKILL_INSTALL_CMD } from "../site-commands";
import { VERSION } from "../site-copy";
import type { EditorialDoc } from "./types";

export const PLAYBOOK_PAGES: Record<string, EditorialDoc> = {
  "study-guide-from-a-paper": {
    slug: "study-guide-from-a-paper",
    path: "/docs/playbooks/study-guide-from-a-paper",
    markdownPath: "/docs/playbooks/study-guide-from-a-paper.md",
    eyebrow: `Playbook 01 · Study Desk · v${VERSION}`,
    title: "Build a color-coded",
    titleEmphasis: "study guide on a paper.",
    metaTitle: "Playbook: Build a Study Guide from a Paper",
    description:
      "Open an arXiv paper beside Claude Code, Codex, or fx, have the agent annotate key claims, caveats, definitions, and equations in its own layer, keep the best marks with k, and export to Obsidian.",
    lead: "Let your coding agent pre-annotate a dense paper in a separate JSON layer so you read faster without cluttering or overwriting your own highlights.",
    badges: [
      "hoja annot apply",
      "4-Color System",
      "Obsidian Export",
      `v${VERSION}`,
    ],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Docs", path: "/docs" },
      {
        name: "Study Guide Playbook",
        path: "/docs/playbooks/study-guide-from-a-paper",
      },
    ],
    prev: { label: "Troubleshooting", path: "/docs/troubleshooting" },
    next: {
      label: "Literature Review with Claude Code",
      path: "/docs/playbooks/literature-review-with-claude-code",
    },
    sections: [
      {
        id: "setup",
        kicker: "01 · Goal & Setup",
        title: "Open the paper",
        emphasis: "beside your agent.",
        blocks: [
          {
            type: "code",
            label: "left pane (reader) + one-time skill install",
            code: `${AGENT_SKILL_INSTALL_CMD}
hoja 1706.03762`,
          },
          {
            type: "p",
            text: "Highlight any passages you already care about in HL mode (press h, pick color 1–4, drag). Your agent reads your existing human marks first so it never duplicates them.",
          },
        ],
      },
      {
        id: "prompt",
        kicker: "02 · Prompt to Paste",
        title: "Ask your agent for",
        emphasis: "an atomic batch.",
        blocks: [
          {
            type: "prompt",
            title: "Study guide prompt",
            prompt:
              "Read the active paper in hoja and inspect my human highlights first. Then apply one atomic study guide batch in your own layer: key claims amber highlight, limitations rose underline, definitions mint highlight, and core equations sky highlight. Keep it to 10–15 high-signal marks.",
            runs: `hoja annot ls --active --by human
hoja 1706.03762 --text
hoja annot apply --active - --by fx --batch study-1 --dry-run < marks.json
hoja annot apply --active - --by fx --batch study-1 < marks.json`,
          },
        ],
      },
      {
        id: "review-export",
        kicker: "03 · Keep & Export",
        title: "Promote marks with k",
        emphasis: "and export to Obsidian.",
        blocks: [
          {
            type: "list",
            items: [
              {
                lead: "Visual separation",
                text: "Your highlights stay solid; agent marks render with dashed underlines and hollow badges. Press v any time to toggle agent visibility.",
              },
              {
                lead: "Promote or reset",
                text: "Open the annotations drawer with t, press k on any agent mark to promote it into your own human layer, or run hoja annot clear --active --by fx to remove the agent layer cleanly.",
              },
              {
                lead: "Save to your vault",
                text: "Export your curated notes (with or without agent layers) into an Obsidian literature note.",
              },
            ],
          },
          {
            type: "code",
            label: "export literature note",
            code: "hoja annot export --active --obsidian --include-agent --output /path/to/vault/attention.md",
          },
          {
            type: "callout",
            tone: "note",
            tag: "When not to use",
            text: "Skip automated annotation batches on pure image scans without an OCR text layer; use --rect coordinates or 2x PNG region handoff instead.",
          },
        ],
      },
    ],
  },

  "literature-review-with-claude-code": {
    slug: "literature-review-with-claude-code",
    path: "/docs/playbooks/literature-review-with-claude-code",
    markdownPath: "/docs/playbooks/literature-review-with-claude-code.md",
    eyebrow: `Playbook 02 · Multi-Paper Research · v${VERSION}`,
    title: "Literature review across",
    titleEmphasis: "20 papers with Claude Code.",
    metaTitle: "Playbook: Literature Review with Claude Code",
    description:
      "Start from one seed arXiv paper, queue cited references in the background using ; link hints, and search every open paper simultaneously with F and hoja ctl search.",
    lead: "Replace twenty browser PDF tabs with one lazy terminal stack that both you and Claude Code can search and append to without losing focus.",
    badges: [
      "; Background Fetch",
      "hoja ctl search",
      "hoja ctl open",
      `v${VERSION}`,
    ],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Docs", path: "/docs" },
      {
        name: "Literature Review",
        path: "/docs/playbooks/literature-review-with-claude-code",
      },
    ],
    prev: {
      label: "Study Guide from a Paper",
      path: "/docs/playbooks/study-guide-from-a-paper",
    },
    next: {
      label: "Implement an Equation",
      path: "/docs/playbooks/implement-an-equation-from-a-paper",
    },
    sections: [
      {
        id: "seed",
        kicker: "01 · Seed the Stack",
        title: "Queue cited papers",
        emphasis: "without breaking flow.",
        blocks: [
          {
            type: "code",
            label: "open seed papers",
            code: "hoja 2305.10601 1706.03762",
          },
          {
            type: "p",
            text: "Whenever a reference list cites another arXiv ID (even plain-text arXiv:YYMM.NNNNN), press ; and type the uppercase chip (A-Z) or Shift+Click. hoja downloads it in a background worker and flips the status counter to 1/2* while your screen stays pinned.",
          },
        ],
      },
      {
        id: "cross-search",
        kicker: "02 · Cross-Stack Synthesis",
        title: "Search every paper",
        emphasis: "from Claude Code.",
        blocks: [
          {
            type: "prompt",
            title: "Cross-stack literature synthesis prompt",
            prompt:
              'Search all papers open in my hoja stack for "ablation" and "scaling", compare their experimental setups, and queue any cited arXiv baseline I am missing into my stack in the background.',
            runs: `hoja ctl status --json
hoja ctl search "ablation" --limit 20 --json
hoja ctl search "scaling" --limit 20 --json
hoja ctl open 2001.08361   # queued in background, no focus stolen`,
          },
          {
            type: "p",
            text: "Inside the TUI, press F to run the exact same cross-stack search yourself, Enter to jump straight into a match in another document, and Backspace to return to where you started.",
          },
        ],
      },
      {
        id: "scope",
        kicker: "03 · Scope",
        title: "When not to use",
        emphasis: "this workflow.",
        blocks: [
          {
            type: "p",
            text: "If you need semantic embedding retrieval across thousands of offline PDFs at once, use a dedicated vector index; hoja ctl search is designed for fast, exact phrase lookup across an active working stack of dozens of open papers.",
          },
        ],
      },
    ],
  },

  "implement-an-equation-from-a-paper": {
    slug: "implement-an-equation-from-a-paper",
    path: "/docs/playbooks/implement-an-equation-from-a-paper",
    markdownPath: "/docs/playbooks/implement-an-equation-from-a-paper.md",
    eyebrow: `Playbook 03 · Paper to Code · v${VERSION}`,
    title: "Implement an equation",
    titleEmphasis: "without mangled LaTeX.",
    metaTitle: "Playbook: Implement an Equation from a Paper",
    description:
      "Crop a dense mathematical equation in hoja at 2x paper-ink density, paste the OSC 52 path into Claude Code, Codex, or fx, and verify your tensor code line by line.",
    lead: "Copy-pasting from a PDF drops fraction bars, transposes, and nested subscripts. Hand off exact 2× pixels instead.",
    badges: [
      "2× region.png",
      "OSC 52 + pbcopy",
      "ctl peek --png",
      `v${VERSION}`,
    ],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Docs", path: "/docs" },
      {
        name: "Implement an Equation",
        path: "/docs/playbooks/implement-an-equation-from-a-paper",
      },
    ],
    prev: {
      label: "Literature Review",
      path: "/docs/playbooks/literature-review-with-claude-code",
    },
    next: {
      label: "Write a Paper Live",
      path: "/docs/playbooks/write-a-paper-with-live-latex",
    },
    sections: [
      {
        id: "snip-or-peek",
        kicker: "01 · Two Ways to Hand Off Pixels",
        title: "Drag a box or let",
        emphasis: "the agent peek.",
        blocks: [
          {
            type: "list",
            items: [
              {
                lead: "Interactive SNIP drag",
                text: "In hoja, press s (SNIP mode) and drag a box over the equation (or press y / @ to capture the visible viewport). hoja writes region.png, selection.md, and meta.json under ~/.cache/hoja/handoff/ and copies the absolute path to your clipboard via OSC 52 + pbcopy.",
              },
              {
                lead: "Zero-click agent peek",
                text: "Leave the equation on screen and tell your agent to capture the visible page directly with hoja ctl peek --png.",
              },
            ],
          },
          {
            type: "prompt",
            title: "Code verification prompt",
            prompt:
              "Inspect the equation currently visible in hoja (capture it as a 2x PNG) and verify src/attention.rs for tensor shapes, scaling factor, and softmax axis.",
            runs: `hoja ctl peek --png --output /tmp/eq-page.png
# Or headless for a specific page at 2400px:
hoja 1706.03762 --png --page 4 --output /tmp/page4.png --width 2400`,
          },
          {
            type: "callout",
            tone: "tip",
            tag: "Narrow splits",
            text: "Press m to toggle per-page auto-crop and f to toggle fit-width so the equation fills a narrow 80-column pane beside your editor.",
          },
        ],
      },
    ],
  },

  "write-a-paper-with-live-latex": {
    slug: "write-a-paper-with-live-latex",
    path: "/docs/playbooks/write-a-paper-with-live-latex",
    markdownPath: "/docs/playbooks/write-a-paper-with-live-latex.md",
    eyebrow: `Playbook 04 · Live Authoring · v${VERSION}`,
    title: "Write math notes or a paper",
    titleEmphasis: "with live --watch.",
    metaTitle: "Playbook: Write a Paper with Live LaTeX & Typst",
    description:
      "Author Markdown with LaTeX math, TeX, or Typst beside your coding agent while hoja --watch recompiles on every save without losing scroll position.",
    lead: "Keep your typeset equations visible in one split while you and your agent iterate on proofs, derivations, or drafts in the other.",
    badges: ["--watch", "~100 ms Markdown", "tectonic", "typst --root"],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Docs", path: "/docs" },
      {
        name: "Write a Paper Live",
        path: "/docs/playbooks/write-a-paper-with-live-latex",
      },
    ],
    prev: {
      label: "Implement an Equation",
      path: "/docs/playbooks/implement-an-equation-from-a-paper",
    },
    next: {
      label: "Books & Web Articles",
      path: "/docs/playbooks/read-books-and-articles-in-terminal",
    },
    sections: [
      {
        id: "loop",
        kicker: "01 · Live Authoring Split",
        title: "Open your draft",
        emphasis: "in watch mode.",
        blocks: [
          {
            type: "code",
            label: "choose your source format",
            code: `hoja derivations.md --watch   # Markdown + $...$ / $$...$$ via Typst + MiTeX
hoja paper.tex --watch        # LaTeX via tectonic
hoja report.typ --watch       # Typst via typst compile --root`,
          },
          {
            type: "prompt",
            title: "Co-authoring prompt",
            prompt:
              "Add the gradient derivation for scaled dot-product attention to derivations.md using standard $$...$$ blocks and verify the rendered page visually with hoja --png if needed.",
            runs: "hoja derivations.md --png --page 1 --output /tmp/draft-p1.png --width 1800",
          },
          {
            type: "p",
            text: "Every time you or the agent saves the file, hoja recompiles in the background and repaints at the exact scroll offset you were reading.",
          },
        ],
      },
    ],
  },

  "read-books-and-articles-in-terminal": {
    slug: "read-books-and-articles-in-terminal",
    path: "/docs/playbooks/read-books-and-articles-in-terminal",
    markdownPath: "/docs/playbooks/read-books-and-articles-in-terminal.md",
    eyebrow: `Playbook 05 · Long-Form Reading · v${VERSION}`,
    title: "Read EPUB books and",
    titleEmphasis: "web articles in your theme.",
    metaTitle: "Playbook: Read EPUB Books and Web Articles in Terminal",
    description:
      "Open DRM-free EPUB books and long-form web articles in Ghostty or Rex through sandboxed Typst, highlight as you read, discuss chapters with your agent, and export to Obsidian.",
    lead: "Bring technical books and long-form essays into the same distraction-free, theme-matched desk you use for papers.",
    badges: ["EPUB", "Web Articles", "defuddle", "Obsidian Export"],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Docs", path: "/docs" },
      {
        name: "Books & Web Articles",
        path: "/docs/playbooks/read-books-and-articles-in-terminal",
      },
    ],
    prev: {
      label: "Write a Paper Live",
      path: "/docs/playbooks/write-a-paper-with-live-latex",
    },
    next: {
      label: "Claude Code Integration",
      path: "/integrations/claude-code",
    },
    sections: [
      {
        id: "open-read",
        kicker: "01 · Open & Read",
        title: "Clean typography,",
        emphasis: "zero browser clutter.",
        blocks: [
          {
            type: "code",
            label: "open an EPUB book or web post",
            code: `hoja book.epub
hoja https://example.com/long-form-essay`,
          },
          {
            type: "p",
            text: "Articles extract clean Markdown via defuddle (or the built-in Rust extractor with HOJA_DEFUDDLE=0) and compile through sandboxed Typst. On wide terminals (160+ columns), press S to read in a side-by-side 2up book spread.",
          },
          {
            type: "prompt",
            title: "Book discussion & export prompt",
            prompt:
              "Read my human highlights on the active book in hoja, answer the questions in my notes, and export a clean Obsidian literature note to /path/to/vault/books/notes.md.",
            runs: `hoja annot ls --active --by human
hoja annot export --active --obsidian --output /path/to/vault/books/notes.md`,
          },
          {
            type: "callout",
            tone: "note",
            tag: "When not to use",
            text: "DRM-locked Kindle/EPUB files are intentionally rejected, and interactive web apps that require client-side JavaScript or login cookies cannot be fetched as static articles.",
          },
        ],
      },
    ],
  },
};
