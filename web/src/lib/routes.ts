import { LAST_MODIFIED, SITE_URL } from "./site-copy";

export interface RouteEntry {
  path: string;
  label: string;
  description: string;
  changeFrequency: "weekly" | "monthly";
  priority: number;
  markdownPath?: string;
}

export const CORE_ROUTES: readonly RouteEntry[] = [
  {
    path: "/",
    label: "hoja",
    description:
      "Interactive OKLab showcase and full overview of hoja, the terminal reading desk for you and your coding agent.",
    changeFrequency: "weekly",
    priority: 1.0,
  },
  {
    path: "/mac",
    label: "Hoja for macOS",
    description:
      "Join the waitlist for Hoja.app on macOS: 120 FPS Metal + Slug GPU Bezier curves, Contact Sheet chapter navigation, live hover loupes, and instant OKLab dark mode.",
    changeFrequency: "weekly",
    priority: 0.95,
  },
  {
    path: "/docs",
    label: "Documentation",
    description:
      "Your first five-minute study session with hoja, install steps, agent prompts, and links to every workflow guide.",
    changeFrequency: "weekly",
    priority: 0.95,
    markdownPath: "/docs.md",
  },
  {
    path: "/compare",
    label: "Compare",
    description:
      "Honest comparison of hoja against tdf, fancy-cat, zathura, macOS Preview/Skim, and pdftotext for coding agents.",
    changeFrequency: "monthly",
    priority: 0.9,
    markdownPath: "/compare.md",
  },
  {
    path: "/engineering/oklab",
    label: "OKLab Ink Transfer",
    description:
      "How hoja renders dark-mode PDFs in a terminal without inverting plot hues or corrupting raster photographs.",
    changeFrequency: "monthly",
    priority: 0.85,
    markdownPath: "/engineering/oklab.md",
  },
  {
    path: "/about",
    label: "About & FAQ",
    description:
      "Architecture overview, scope boundaries, terminal support, and frequently asked questions about hoja.",
    changeFrequency: "monthly",
    priority: 0.85,
    markdownPath: "/about.md",
  },
  {
    path: "/changelog",
    label: "Changelog",
    description:
      "Release history for hoja from v0.1.0 through v0.2.3 with verified features and capabilities.",
    changeFrequency: "weekly",
    priority: 0.75,
    markdownPath: "/changelog.md",
  },
] as const;

export const DOCS_SUBROUTES: readonly RouteEntry[] = [
  {
    path: "/docs/formats",
    label: "Formats & Inputs",
    description:
      "Open local PDFs, remote PDFs, encrypted PDFs, arXiv IDs, web articles via defuddle + Typst, EPUB books, and .typ/.tex/.md files.",
    changeFrequency: "monthly",
    priority: 0.85,
    markdownPath: "/docs/formats.md",
  },
  {
    path: "/docs/citations",
    label: "Citations & Stack",
    description:
      "Follow citations with ; link hints, background fetch arXiv mentions, manage a 20-paper stack, and search cross-stack with F.",
    changeFrequency: "monthly",
    priority: 0.85,
    markdownPath: "/docs/citations.md",
  },
  {
    path: "/docs/agents",
    label: "Coding Agents",
    description:
      "Connect Claude Code, Codex, or fx via npx skills add crafter-station/hoja, hoja ctl peek/open/search, layered annotations, and 2x equation handoff.",
    changeFrequency: "weekly",
    priority: 0.9,
    markdownPath: "/docs/agents.md",
  },
  {
    path: "/docs/obsidian",
    label: "Obsidian Export",
    description:
      "Turn human and agent highlights into YAML-frontmatter Obsidian literature notes with hoja annot export --obsidian.",
    changeFrequency: "monthly",
    priority: 0.85,
    markdownPath: "/docs/obsidian.md",
  },
  {
    path: "/docs/watch",
    label: "Live Watch",
    description:
      "Live-compile Markdown math, LaTeX via tectonic, and Typst with --watch while keeping scroll position intact.",
    changeFrequency: "monthly",
    priority: 0.8,
    markdownPath: "/docs/watch.md",
  },
  {
    path: "/docs/tmux",
    label: "tmux & Graphics",
    description:
      "Fix Kitty Graphics Protocol passthrough inside tmux with allow-passthrough on and diagnose rendering with hoja doctor.",
    changeFrequency: "monthly",
    priority: 0.85,
    markdownPath: "/docs/tmux.md",
  },
  {
    path: "/docs/cli",
    label: "CLI & Controls",
    description:
      "Complete CLI flags, exit codes, keyboard shortcuts, JSON payloads, storage paths, and security invariants.",
    changeFrequency: "weekly",
    priority: 0.85,
    markdownPath: "/docs/cli.md",
  },
  {
    path: "/docs/troubleshooting",
    label: "Troubleshooting",
    description:
      "Diagnose libpdfium setup, blank frames, OSC 10/11 colors, typst/tectonic, DRM EPUBs, HOJA_DATA_DIR, and exit codes 3 and 4.",
    changeFrequency: "monthly",
    priority: 0.8,
    markdownPath: "/docs/troubleshooting.md",
  },
] as const;

export const PLAYBOOK_ROUTES: readonly RouteEntry[] = [
  {
    path: "/docs/playbooks/study-guide-from-a-paper",
    label: "Study Guide from a Paper",
    description:
      "Have your coding agent build a color-coded annotation layer on a paper, promote useful marks with k, and export to Obsidian.",
    changeFrequency: "monthly",
    priority: 0.8,
    markdownPath: "/docs/playbooks/study-guide-from-a-paper.md",
  },
  {
    path: "/docs/playbooks/literature-review-with-claude-code",
    label: "Literature Review with Claude Code",
    description:
      "Open a seed paper, queue cited arXiv papers in the background with ;, and search across the whole stack with Claude Code.",
    changeFrequency: "monthly",
    priority: 0.85,
    markdownPath: "/docs/playbooks/literature-review-with-claude-code.md",
  },
  {
    path: "/docs/playbooks/implement-an-equation-from-a-paper",
    label: "Implement an Equation",
    description:
      "Snip a dense LaTeX equation as a 2x paper-ink PNG over OSC 52 and verify your Rust or Python implementation beside the paper.",
    changeFrequency: "monthly",
    priority: 0.8,
    markdownPath: "/docs/playbooks/implement-an-equation-from-a-paper.md",
  },
  {
    path: "/docs/playbooks/write-a-paper-with-live-latex",
    label: "Write a Paper Live",
    description:
      "Edit Markdown math, LaTeX, or Typst alongside a coding agent while hoja --watch keeps your viewport pinned.",
    changeFrequency: "monthly",
    priority: 0.8,
    markdownPath: "/docs/playbooks/write-a-paper-with-live-latex.md",
  },
  {
    path: "/docs/playbooks/read-books-and-articles-in-terminal",
    label: "Books & Web Articles",
    description:
      "Read EPUB books and long-form web articles in your terminal theme with highlights, notes, and Obsidian literature export.",
    changeFrequency: "monthly",
    priority: 0.75,
    markdownPath: "/docs/playbooks/read-books-and-articles-in-terminal.md",
  },
] as const;

export const INTEGRATION_ROUTES: readonly RouteEntry[] = [
  {
    path: "/integrations/claude-code",
    label: "Claude Code",
    description:
      "Read papers, annotate in an isolated --by claude layer, and search multi-paper stacks from Claude Code.",
    changeFrequency: "monthly",
    priority: 0.85,
    markdownPath: "/integrations/claude-code.md",
  },
  {
    path: "/integrations/codex",
    label: "Codex",
    description:
      "Pair OpenAI Codex with hoja using embedded skills, headless 2x PNG math extraction, and live stack control.",
    changeFrequency: "monthly",
    priority: 0.85,
    markdownPath: "/integrations/codex.md",
  },
  {
    path: "/integrations/fx",
    label: "fx",
    description:
      "Drive a live hoja reading desk beside fx with HOJA_ANCHOR, ctl peek, atomic study guides, and Obsidian export.",
    changeFrequency: "monthly",
    priority: 0.8,
    markdownPath: "/integrations/fx.md",
  },
  {
    path: "/integrations/ghostty",
    label: "Ghostty",
    description:
      "Run hoja at 100+ FPS inside Ghostty over Kitty Graphics Protocol with OSC 10/11 theme sync and OSC 52 handoff.",
    changeFrequency: "monthly",
    priority: 0.85,
    markdownPath: "/integrations/ghostty.md",
  },
  {
    path: "/integrations/rex",
    label: "Rex",
    description:
      "Install the native Rex Lua plugin with hoja rex install for Cmd+Shift+P actions and automatic HOJA_ANCHOR pane pairing.",
    changeFrequency: "monthly",
    priority: 0.8,
    markdownPath: "/integrations/rex.md",
  },
  {
    path: "/integrations/tmux",
    label: "tmux",
    description:
      "Automatic Kitty graphics passthrough inside tmux plus allow-passthrough diagnostics via hoja doctor.",
    changeFrequency: "monthly",
    priority: 0.8,
    markdownPath: "/integrations/tmux.md",
  },
  {
    path: "/integrations/obsidian",
    label: "Obsidian",
    description:
      "Export page-grouped quotes and agent annotations into Obsidian literature notes with YAML frontmatter.",
    changeFrequency: "monthly",
    priority: 0.85,
    markdownPath: "/integrations/obsidian.md",
  },
  {
    path: "/integrations/arxiv",
    label: "arXiv",
    description:
      "Open papers by arXiv ID, auto-crop vertical margin stamps, and queue cited arXiv mentions in the background with ;.",
    changeFrequency: "monthly",
    priority: 0.85,
    markdownPath: "/integrations/arxiv.md",
  },
] as const;

export const ALL_ROUTES: readonly RouteEntry[] = [
  ...CORE_ROUTES,
  ...DOCS_SUBROUTES,
  ...PLAYBOOK_ROUTES,
  ...INTEGRATION_ROUTES,
];

export function routeUrl(path: string): string {
  return path === "/" ? SITE_URL : `${SITE_URL}${path}`;
}

export const SITEMAP_LAST_MODIFIED = new Date(`${LAST_MODIFIED}T00:00:00.000Z`);
