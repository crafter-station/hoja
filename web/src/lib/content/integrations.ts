import { AGENT_SKILL_INSTALL_CMD } from "../site-commands";
import { VERSION } from "../site-copy";
import type { EditorialDoc } from "./types";

export const INTEGRATION_PAGES: Record<string, EditorialDoc> = {
  "claude-code": {
    slug: "claude-code",
    path: "/integrations/claude-code",
    markdownPath: "/integrations/claude-code.md",
    eyebrow: `Integration · Claude Code · v${VERSION}`,
    title: "Read PDFs and papers",
    titleEmphasis: "with Claude Code.",
    metaTitle: "hoja + Claude Code: Read & Annotate PDFs in Terminal",
    description:
      "Connect Claude Code to hoja via npx skills add crafter-station/hoja so Claude peeks at your visible page, searches every open paper, writes dashed annotations, and receives 2x equation PNGs.",
    lead: "Stop pasting broken PDF text into Claude Code. Run hoja in the adjacent Ghostty or Rex split and let Claude read the exact page, open citations, and annotate its own layer.",
    badges: [
      "Claude Code",
      "npx skills add",
      "Isolated --by claude",
      `v${VERSION}`,
    ],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Integrations", path: "/docs/agents" },
      { name: "Claude Code", path: "/integrations/claude-code" },
    ],
    prev: { label: "Coding Agents Guide", path: "/docs/agents" },
    next: { label: "Codex Integration", path: "/integrations/codex" },
    sections: [
      {
        id: "setup",
        kicker: "01 · Setup",
        title: "Install hoja and",
        emphasis: "the agent skill.",
        blocks: [
          {
            type: "code",
            label: "two commands to connect Claude Code",
            code: `curl -fsSL https://hoja.crafter.run/install.sh | sh
hoja setup
${AGENT_SKILL_INSTALL_CMD}`,
          },
          {
            type: "p",
            text: "The installed hoja skill points Claude Code to the embedded binary playbooks (hoja skills get core, annotate, and rex), guaranteeing instructions always match your exact installed version.",
          },
        ],
      },
      {
        id: "workflows",
        kicker: "02 · Daily Workflows",
        title: "Prompts that work",
        emphasis: "out of the box.",
        blocks: [
          {
            type: "prompt",
            title: "Explain the visible page & annotate",
            prompt:
              "Peek at the page currently open in hoja as a 2x PNG, explain Equation (1), and add color-coded annotations into --by claude without touching my human marks.",
            runs: `hoja ctl peek --png --output /tmp/visible.png
hoja annot ls --active --by human
hoja annot apply --active - --by claude --batch study-1 < marks.json`,
          },
          {
            type: "p",
            text: "For a specific formula or figure, drag a SNIP box in hoja (mode s) and paste the OSC 52 path directly into Claude Code: Claude reads the crisp 2x paper-ink region.png alongside selection.md and meta.json.",
          },
        ],
      },
      {
        id: "when-not",
        kicker: "03 · Boundaries",
        title: "When not to use",
        emphasis: "this setup.",
        blocks: [
          {
            type: "p",
            text: "If you run Claude Code in an SSH session without Kitty graphics support or inside macOS Terminal.app, you can still use headless hoja --text and --png commands, but the live interactive TUI reader requires Ghostty, Rex, or another Kitty-graphics terminal.",
          },
        ],
      },
    ],
  },

  codex: {
    slug: "codex",
    path: "/integrations/codex",
    markdownPath: "/integrations/codex.md",
    eyebrow: `Integration · Codex · v${VERSION}`,
    title: "Pair OpenAI Codex",
    titleEmphasis: "with a live PDF desk.",
    metaTitle: "hoja + Codex: Read Papers & Extract 2x Math PNGs",
    description:
      "Teach OpenAI Codex to extract exact page text and 2x equation PNGs from PDFs, search multi-paper stacks via hoja ctl search, and write annotations into --by codex.",
    lead: "Give Codex direct CLI access to your open papers, stack search, and isolated --by codex annotations while you read pixel-exact LaTeX beside it.",
    badges: [
      "OpenAI Codex",
      "Headless --text / --png",
      "Isolated --by codex",
      `v${VERSION}`,
    ],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Integrations", path: "/docs/agents" },
      { name: "Codex", path: "/integrations/codex" },
    ],
    prev: { label: "Claude Code", path: "/integrations/claude-code" },
    next: { label: "fx", path: "/integrations/fx" },
    sections: [
      {
        id: "setup",
        kicker: "01 · Setup",
        title: "Install the skill",
        emphasis: "and binary.",
        blocks: [
          {
            type: "code",
            label: "setup for Codex",
            code: `brew install crafter-station/tap/hoja
${AGENT_SKILL_INSTALL_CMD}
hoja doctor`,
          },
        ],
      },
      {
        id: "workflows",
        kicker: "02 · Codex Workflows",
        title: "Headless extraction",
        emphasis: "and live stack control.",
        blocks: [
          {
            type: "prompt",
            title: "Verify code against a paper in Codex",
            prompt:
              "Use hoja to inspect page 4 of arXiv:1706.03762 at 2400px PNG width, cross-check our attention implementation, and highlight any caveats in --by codex.",
            runs: `hoja 1706.03762 --png --page 4 --output /tmp/p4.png --width 2400
hoja ctl search "multi-head" --limit 20 --json
hoja annot add --active --by codex --page 4 --match "scaled dot-product attention" --color mint`,
          },
          {
            type: "p",
            text: "Strict exit codes (3 for no_match/no_live_reader, 4 for ambiguous match) let Codex retry deterministically with --occurrence K instead of guessing silently.",
          },
        ],
      },
    ],
  },

  fx: {
    slug: "fx",
    path: "/integrations/fx",
    markdownPath: "/integrations/fx.md",
    eyebrow: `Integration · fx · v${VERSION}`,
    title: "Co-read beside fx",
    titleEmphasis: "in Rex or Ghostty.",
    metaTitle: "hoja + fx: Live Reading Desk & Study Guides",
    description:
      "Run hoja beside fx with HOJA_ANCHOR pane pairing, ctl peek, background citation pushes, isolated --by fx study guides, and Obsidian literature note export.",
    lead: "fx and hoja share the same terminal window: fx inspects your visible page, queues cited arXiv papers without stealing focus, writes --by fx annotations, and exports to Obsidian.",
    badges: ["fx", "HOJA_ANCHOR", "Isolated --by fx", `v${VERSION}`],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Integrations", path: "/docs/agents" },
      { name: "fx", path: "/integrations/fx" },
    ],
    prev: { label: "Codex", path: "/integrations/codex" },
    next: { label: "Ghostty", path: "/integrations/ghostty" },
    sections: [
      {
        id: "pairing",
        kicker: "01 · Pairing",
        title: "One desk,",
        emphasis: "zero focus theft.",
        blocks: [
          {
            type: "code",
            label: "install skill + Rex plugin",
            code: `${AGENT_SKILL_INSTALL_CMD}
hoja rex install
hoja 1706.03762`,
          },
          {
            type: "prompt",
            title: "Ask fx during a study session",
            prompt:
              "Look at the page I have open in hoja, read my human highlights first, explain what I underlined, and export our combined notes to Obsidian when we finish.",
            runs: `hoja ctl peek --text
hoja annot ls --active --by human
hoja annot export --active --obsidian --include-agent --output /path/to/vault/note.md`,
          },
        ],
      },
    ],
  },

  ghostty: {
    slug: "ghostty",
    path: "/integrations/ghostty",
    markdownPath: "/integrations/ghostty.md",
    eyebrow: `Integration · Ghostty · v${VERSION}`,
    title: "Pixel-exact PDFs",
    titleEmphasis: "inside Ghostty.",
    metaTitle: "Ghostty PDF Viewer: hoja over Kitty Graphics Protocol",
    description:
      "Run hoja inside Ghostty for 100+ FPS GPU-scrolled PDFs, automatic OSC 10/11 OKLab theme recoloring, OSC 52 equation handoff, and split-pane coding agent workflows.",
    lead: "Ghostty is a primary tested target for hoja: native Kitty Graphics Protocol, OSC 10/11 theme queries, and OSC 52 clipboard work out of the box.",
    badges: ["Ghostty", "Kitty Graphics", "OSC 10/11 + 52", "100+ FPS"],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Integrations", path: "/docs/agents" },
      { name: "Ghostty", path: "/integrations/ghostty" },
    ],
    prev: { label: "fx", path: "/integrations/fx" },
    next: { label: "Rex", path: "/integrations/rex" },
    sections: [
      {
        id: "verify",
        kicker: "01 · Quick Check",
        title: "Verify Ghostty graphics",
        emphasis: "in one command.",
        blocks: [
          {
            type: "code",
            label: "run inside Ghostty",
            code: `hoja setup
hoja doctor
hoja 1706.03762 --perf`,
          },
          {
            type: "list",
            items: [
              {
                lead: "Auto theme match",
                text: "hoja queries Ghostty's live background and foreground via OSC 10/11 and computes a 64^3 OKLab LUT so pages blend seamlessly into your Ghostty theme.",
              },
              {
                lead: "Split-pane ergonomics",
                text: "Open a vertical Ghostty split (Cmd+D) with hoja on the left and your coding agent on the right; auto-crop trims 26% horizontal margin whitespace automatically.",
              },
              {
                lead: "tmux inside Ghostty",
                text: "If you also run tmux inside Ghostty, add set -g allow-passthrough on to ~/.tmux.conf.",
              },
            ],
          },
        ],
      },
    ],
  },

  rex: {
    slug: "rex",
    path: "/integrations/rex",
    markdownPath: "/integrations/rex.md",
    eyebrow: `Integration · Rex Terminal · v${VERSION}`,
    title: "Native Rex plugin",
    titleEmphasis: "and HOJA_ANCHOR splits.",
    metaTitle: "hoja + Rex: Native Lua Plugin & Agent Reading Desk",
    description:
      "Install hoja's native Rex Lua plugin with hoja rex install for 6 Cmd+Shift+P palette actions and automatic HOJA_ANCHOR pairing between your reader and agent panes.",
    lead: "Launch papers straight from Rex's command palette and let your agent pane drive that exact reader without spawning duplicate splits.",
    badges: ["hoja rex install", "Cmd+Shift+P", "HOJA_ANCHOR", `v${VERSION}`],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Integrations", path: "/docs/agents" },
      { name: "Rex", path: "/integrations/rex" },
    ],
    prev: { label: "Ghostty", path: "/integrations/ghostty" },
    next: { label: "tmux", path: "/integrations/tmux" },
    sections: [
      {
        id: "plugin",
        kicker: "01 · Install Plugin",
        title: "Six palette actions",
        emphasis: "in one command.",
        blocks: [
          {
            type: "code",
            label: "install or remove Rex Lua plugin",
            code: `hoja rex install
hoja skills get rex`,
          },
          {
            type: "table",
            headers: ["Palette action (Cmd+Shift+P)", "Behavior"],
            rows: [
              [
                "Hoja: Open PDF / Paper / File",
                "Reuses anchored live reader via ctl open --focus, else opens a split",
              ],
              [
                "Hoja: Open Side-by-Side (New Split)",
                "Always opens a fresh split for comparing two papers",
              ],
              [
                "Hoja: Watch File (Live LaTeX / Markdown)",
                "Opens a live --watch split beside your editor",
              ],
              [
                "Hoja: Open arXiv Paper or PDF URL",
                "Reuses anchored reader or opens a split",
              ],
              [
                "Hoja: Switch Document",
                "Picks from the current repo stack and switches",
              ],
              ["Hoja: Doctor", "Runs hoja doctor in a split"],
            ],
          },
        ],
      },
    ],
  },

  tmux: {
    slug: "tmux",
    path: "/integrations/tmux",
    markdownPath: "/integrations/tmux.md",
    eyebrow: `Integration · tmux · v${VERSION}`,
    title: "Automatic Kitty graphics",
    titleEmphasis: "passthrough in tmux.",
    metaTitle: "hoja + tmux: Kitty Graphics Passthrough Setup",
    description:
      "How hoja automatically wraps Kitty graphics frames for tmux and how to enable allow-passthrough on so PDFs render cleanly inside tmux panes.",
    lead: "Run hoja inside tmux without manual escape hacks. One tmux setting unlocks full GPU-scrolled frames.",
    badges: ["tmux", "allow-passthrough on", "hoja doctor", `v${VERSION}`],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Integrations", path: "/docs/agents" },
      { name: "tmux", path: "/integrations/tmux" },
    ],
    prev: { label: "Rex", path: "/integrations/rex" },
    next: { label: "Obsidian", path: "/integrations/obsidian" },
    sections: [
      {
        id: "setup",
        kicker: "01 · Configuration",
        title: "One line in",
        emphasis: "~/.tmux.conf.",
        blocks: [
          {
            type: "code",
            label: "enable passthrough and verify",
            code: `tmux set -g allow-passthrough on
hoja doctor`,
          },
          {
            type: "p",
            text: "Whenever TMUX is present in the environment, hoja automatically wraps each Kitty graphics frame in \\x1bPtmux;... APC passthrough sequences. See the full troubleshooting guide on /docs/tmux.",
          },
        ],
      },
    ],
  },

  obsidian: {
    slug: "obsidian",
    path: "/integrations/obsidian",
    markdownPath: "/integrations/obsidian.md",
    eyebrow: `Integration · Obsidian · v${VERSION}`,
    title: "From terminal highlights",
    titleEmphasis: "to Obsidian literature notes.",
    metaTitle: "hoja + Obsidian: Export PDF Highlights as Literature Notes",
    description:
      "Export your PDF, arXiv, EPUB, and web article highlights into Obsidian-safe Markdown literature notes with YAML frontmatter, page-grouped quotes, and optional agent layers.",
    lead: "Read in your terminal, promote the best agent annotations with k, and write a clean YAML-frontmatter note straight into your Obsidian vault.",
    badges: [
      "Obsidian",
      "YAML Frontmatter",
      "0600 Atomic Write",
      `v${VERSION}`,
    ],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Integrations", path: "/docs/agents" },
      { name: "Obsidian", path: "/integrations/obsidian" },
    ],
    prev: { label: "tmux", path: "/integrations/tmux" },
    next: { label: "arXiv", path: "/integrations/arxiv" },
    sections: [
      {
        id: "workflow",
        kicker: "01 · Vault Export",
        title: "Zero manual",
        emphasis: "copy-paste.",
        blocks: [
          {
            type: "code",
            label: "write straight into your vault",
            code: `hoja annot export --active --obsidian --output /path/to/vault/01_Inbox/attention.md
hoja annot export --active --obsidian --include-agent --output /path/to/vault/01_Inbox/attention.md`,
          },
          {
            type: "p",
            text: "Quotes and notes group by page, Obsidian-sensitive characters (brackets, pipes, hashes) are escaped automatically, writes happen atomically at mode 0600, and existing vault files are never overwritten without --force.",
          },
        ],
      },
    ],
  },

  arxiv: {
    slug: "arxiv",
    path: "/integrations/arxiv",
    markdownPath: "/integrations/arxiv.md",
    eyebrow: `Integration · arXiv · v${VERSION}`,
    title: "An arXiv reading desk",
    titleEmphasis: "in one terminal pane.",
    metaTitle: "Read arXiv Papers in Terminal with hoja",
    description:
      "Open papers by arXiv ID, auto-crop vertical arXiv margin stamps, follow plain-text arXiv:YYMM.NNNNN citations with ; in the background, and search 20+ papers at once.",
    lead: "Type an arXiv ID instead of hunting PDFs in a browser, follow citations right off the reference list, and study dense LaTeX beside your coding agent.",
    badges: [
      "arXiv IDs",
      "Margin Stamp Auto-Crop",
      "; Citation Hints",
      `v${VERSION}`,
    ],
    breadcrumbs: [
      { name: "hoja", path: "/" },
      { name: "Integrations", path: "/docs/agents" },
      { name: "arXiv", path: "/integrations/arxiv" },
    ],
    prev: { label: "Obsidian", path: "/integrations/obsidian" },
    next: { label: "Honest Comparison", path: "/compare" },
    sections: [
      {
        id: "arxiv-desk",
        kicker: "01 · arXiv Ergonomics",
        title: "Built for dense",
        emphasis: "ML & math preprints.",
        blocks: [
          {
            type: "code",
            label: "open one ID or a stack",
            code: `hoja 1706.03762
hoja 2305.10601 1706.03762 https://arxiv.org/abs/2005.14165`,
          },
          {
            type: "list",
            items: [
              {
                lead: "Margin stamp stripping",
                text: "Per-page-size auto-crop ignores the single-page vertical arXiv watermark stamp so narrow split panes reclaim ~26% horizontal reading width.",
              },
              {
                lead: "Plain-text citation hints",
                text: "Press ; and hoja chips even unlinked arXiv:YYMM.NNNNN references in mint; uppercase A-Z downloads them into your stack in the background.",
              },
              {
                lead: "Readable stack titles",
                text: "Human titles are extracted from PDF metadata or page-1 typography so your switcher shows Attention Is All You Need instead of 1706.03762.pdf.",
              },
            ],
          },
        ],
      },
    ],
  },
};
