export type InstallChannelId = "curl" | "brew" | "bun" | "npm" | "cargo";

export interface InstallChannelSpec {
  id: InstallChannelId;
  label: string;
  cmd: string;
  note: string;
}

export const INSTALL_CHANNELS: readonly InstallChannelSpec[] = [
  {
    id: "curl",
    label: "curl",
    cmd: "curl -fsSL https://hoja.crafter.run/install.sh | sh",
    note: "macOS · Linux",
  },
  {
    id: "brew",
    label: "brew",
    cmd: "brew install crafter-station/tap/hoja",
    note: "Homebrew",
  },
  {
    id: "bun",
    label: "bun",
    cmd: "bun add -g @crafter/hoja",
    note: "Bun · MIT",
  },
  {
    id: "npm",
    label: "npm",
    cmd: "npm install -g @crafter/hoja",
    note: "npm · MIT",
  },
  {
    id: "cargo",
    label: "cargo",
    cmd: "cargo install hoja",
    note: "crates.io · MIT",
  },
] as const;

export const AGENT_SKILL_INSTALL_CMD = "npx skills add crafter-station/hoja";

export interface VerifiedHojaCommand {
  id: string;
  subcommand: readonly string[];
  requiredFlags: readonly string[];
  cmd: string;
  summary: string;
}

/**
 * Single source of truth for every `hoja` command displayed on the landing page,
 * docs, playbooks, and integrations. `site-commands.test.ts` checks every entry's
 * subcommand path and flags against `hoja <subcmd> --help` when `hoja` is installed.
 */
export const VERIFIED_HOJA_COMMANDS: readonly VerifiedHojaCommand[] = [
  {
    id: "setup",
    subcommand: ["setup"],
    requiredFlags: [],
    cmd: "hoja setup",
    summary: "Download and SHA-256 verify pinned libpdfium",
  },
  {
    id: "doctor",
    subcommand: ["doctor"],
    requiredFlags: [],
    cmd: "hoja doctor",
    summary: "Verify Kitty graphics, OSC 10/11, pdfium, tectonic, typst, tmux",
  },
  {
    id: "open-arxiv",
    subcommand: [],
    requiredFlags: [],
    cmd: "hoja 1706.03762",
    summary: "Fetch and read an arXiv paper in your terminal theme",
  },
  {
    id: "open-pdf",
    subcommand: [],
    requiredFlags: [],
    cmd: "hoja document.pdf",
    summary: "Open any local PDF, slide deck, or book",
  },
  {
    id: "open-article",
    subcommand: [],
    requiredFlags: [],
    cmd: "hoja https://example.com/post",
    summary: "Extract a web article and render through sandboxed Typst",
  },
  {
    id: "open-epub",
    subcommand: [],
    requiredFlags: [],
    cmd: "hoja book.epub",
    summary: "Unpack an EPUB in memory and render through Typst",
  },
  {
    id: "open-encrypted",
    subcommand: [],
    requiredFlags: ["--password"],
    cmd: "hoja secret.pdf --password 'hunter2'",
    summary: "Open a password-protected PDF in memory",
  },
  {
    id: "watch-md",
    subcommand: [],
    requiredFlags: ["--watch"],
    cmd: "hoja sample-math.md --watch",
    summary: "Live-compile Markdown with LaTeX math through Typst + MiTeX",
  },
  {
    id: "watch-tex",
    subcommand: [],
    requiredFlags: ["--watch"],
    cmd: "hoja paper.tex --watch",
    summary: "Live-compile LaTeX via tectonic without losing scroll",
  },
  {
    id: "watch-typ",
    subcommand: [],
    requiredFlags: ["--watch"],
    cmd: "hoja notes.typ --watch",
    summary: "Live-compile Typst source with --root on save",
  },
  {
    id: "headless-text",
    subcommand: [],
    requiredFlags: ["--text", "--page"],
    cmd: "hoja 1706.03762 --text --page 4",
    summary: "Extract page text headlessly for an agent",
  },
  {
    id: "headless-png",
    subcommand: [],
    requiredFlags: ["--png", "--page", "--output", "--width"],
    cmd: "hoja 1706.03762 --png --page 4 --output /tmp/page4.png --width 2400",
    summary: "Render a 2x page PNG headlessly for dense math or figures",
  },
  {
    id: "ctl-ls",
    subcommand: ["ctl", "ls"],
    requiredFlags: ["--json"],
    cmd: "hoja ctl ls --json",
    summary: "List live hoja readers with pid, stack, anchor, and active title",
  },
  {
    id: "ctl-open",
    subcommand: ["ctl", "open"],
    requiredFlags: [],
    cmd: "hoja ctl open 2305.10601",
    summary: "Push a cited paper into the live stack without stealing focus",
  },
  {
    id: "ctl-peek-text",
    subcommand: ["ctl", "peek"],
    requiredFlags: ["--text"],
    cmd: "hoja ctl peek --text",
    summary: "Read the page currently on screen without moving the reader",
  },
  {
    id: "ctl-peek-png",
    subcommand: ["ctl", "peek"],
    requiredFlags: ["--png", "--output"],
    cmd: "hoja ctl peek --png --output /tmp/live.png",
    summary: "Capture the visible page as PNG without stealing focus",
  },
  {
    id: "ctl-search",
    subcommand: ["ctl", "search"],
    requiredFlags: ["--limit", "--json"],
    cmd: 'hoja ctl search "ablation" --limit 20 --json',
    summary: "Search every open document in the stack from the agent pane",
  },
  {
    id: "ctl-goto",
    subcommand: ["ctl", "goto"],
    requiredFlags: ["--page"],
    cmd: "hoja ctl goto --page 7",
    summary: "Jump the active document to a specific page",
  },
  {
    id: "annot-ls",
    subcommand: ["annot", "ls"],
    requiredFlags: ["--active", "--by"],
    cmd: "hoja annot ls --active --by human",
    summary: "Inspect human highlights and notes on the active paper",
  },
  {
    id: "annot-add",
    subcommand: ["annot", "add"],
    requiredFlags: ["--active", "--by", "--page", "--match", "--color"],
    cmd: 'hoja annot add --active --by fx --page 3 --match "scaled dot-product attention" --color mint',
    summary: "Write one highlight into an isolated agent layer",
  },
  {
    id: "annot-apply",
    subcommand: ["annot", "apply"],
    requiredFlags: ["--active", "--by", "--batch"],
    cmd: "hoja annot apply --active - --by fx --batch study-1 < marks.json",
    summary: "Apply an atomic color-coded study guide batch in one repaint",
  },
  {
    id: "annot-export",
    subcommand: ["annot", "export"],
    requiredFlags: ["--active", "--obsidian", "--include-agent", "--output"],
    cmd: "hoja annot export --active --obsidian --include-agent --output papers/attention.md",
    summary: "Export highlights and notes to an Obsidian literature note",
  },
  {
    id: "annot-clear",
    subcommand: ["annot", "clear"],
    requiredFlags: ["--active", "--by"],
    cmd: "hoja annot clear --active --by fx",
    summary: "Remove an agent layer while keeping human highlights untouched",
  },
  {
    id: "skills-get",
    subcommand: ["skills", "get"],
    requiredFlags: ["--full"],
    cmd: "hoja skills get core --full",
    summary: "Read the embedded playbook shipped inside the installed binary",
  },
  {
    id: "rex-install",
    subcommand: ["rex", "install"],
    requiredFlags: [],
    cmd: "hoja rex install",
    summary: "Install Rex Cmd+Shift+P palette actions with HOJA_ANCHOR wiring",
  },
] as const;

export function getCommand(id: string): string {
  const entry = VERIFIED_HOJA_COMMANDS.find((item) => item.id === id);
  if (!entry) {
    throw new Error(`Unknown hoja command id: ${id}`);
  }
  return entry.cmd;
}
