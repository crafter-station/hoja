export const SITE_URL = "https://hoja.crafter.run";

export const TITLE =
  "hoja: Terminal PDF, Paper & LaTeX Reader for Ghostty and Rex";

export const DESCRIPTION =
  "Read any PDF, arXiv paper, slide deck, or live Markdown/LaTeX in Ghostty and Rex. Continuous scroll, OKLab theme ink, highlights, notes, agent handoff.";

export const OG_ALT = "hoja: every PDF belongs in terminal glass";

export const HERO_H1: readonly [string, string] = [
  "Every PDF belongs",
  "in terminal glass.",
];

export const HERO_LEAD =
  "Read any PDF, URL, arXiv paper, or live LaTeX with continuous scroll in your terminal theme. OKLab 64³ ink keeps plot hues and leaves dark slides untouched.";

export const CH1_TELEMETRY = "OKLab 64³ · keeps hue · skips dark slides";

export const FINALE_SUB = "Read PDFs, papers, and LaTeX where you write code.";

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
