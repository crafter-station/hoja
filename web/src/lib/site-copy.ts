export const SITE_URL = "https://hoja.crafter.run";
export const GITHUB_URL = "https://github.com/crafter-station/hoja";
export const CRATES_URL = "https://crates.io/crates/hoja";
export const NPM_URL = "https://www.npmjs.com/package/@crafter/hoja";
export const BREW_TAP_URL = "https://github.com/crafter-station/homebrew-tap";

export const VERSION = "0.2.1";
export const LAST_MODIFIED = "2026-11-30";

export const CANONICAL_ONE_LINER =
  "Terminal reader for PDFs, arXiv papers, web articles, EPUB, Typst, and LaTeX built for you and your coding agent, in Ghostty and Rex.";

export const TITLE =
  "hoja: Terminal PDF & Paper Reader Built for Coding Agents";

export const DESCRIPTION =
  "Read PDFs, arXiv papers, web articles, EPUB, and live LaTeX in Ghostty or Rex. Your coding agent reads the same page, opens citations, and marks its own layer.";

export const OG_ALT =
  "hoja: open anything and read it with your coding agent in terminal glass";

export const HERO_H1: readonly [string, string] = [
  "Open anything.",
  "With your agent.",
];

export const HERO_LEAD =
  "PDFs, arXiv papers, web articles, EPUB books, and live LaTeX or Typst in your terminal theme. Follow citations with ;, let Claude Code, Codex, or fx mark its own layer, and export to Obsidian.";

export const CH1_TELEMETRY = "PDF · arXiv · Web · EPUB · Typst · OKLab 64³";

export const FINALE_SUB =
  "The terminal reading desk for you and your coding agent.";

export const ENTITY_IDS = {
  organization: "https://crafter.run/#organization",
  person: "https://www.railly.dev/#person",
  website: `${SITE_URL}/#website`,
  app: `${SITE_URL}/#app`,
  source: `${SITE_URL}/#source`,
  aboutPage: `${SITE_URL}/about#page`,
  aboutBreadcrumb: `${SITE_URL}/about#breadcrumb`,
  aboutFaq: `${SITE_URL}/about#faq`,
} as const;
