import { findDocByMarkdownSegments, renderDocToMarkdown } from "@/lib/content";
import { ALL_ROUTES, routeUrl } from "@/lib/routes";
import { CANONICAL_ONE_LINER, SITE_URL, VERSION } from "@/lib/site-copy";

function renderDocsIndexMarkdown(): string {
  const lines = [
    `# hoja Documentation (v${VERSION})`,
    "",
    `> ${CANONICAL_ONE_LINER}`,
    "",
    `- Canonical URL: ${SITE_URL}/docs`,
    "",
    "## First 5-minute session",
    "",
    "```sh",
    "curl -fsSL https://hoja.crafter.run/install.sh | sh",
    "hoja setup",
    "hoja doctor",
    "npx skills add crafter-station/hoja",
    "hoja 1706.03762",
    "```",
    "",
    "## Guides & Playbooks",
    "",
    ...ALL_ROUTES.filter((r) => r.path.startsWith("/docs/")).map(
      (r) => `- [${r.label}](${routeUrl(r.path)}): ${r.description}`,
    ),
    "",
  ];
  return lines.join("\n");
}

function renderAboutMarkdown(): string {
  return [
    `# About hoja (v${VERSION})`,
    "",
    `> ${CANONICAL_ONE_LINER}`,
    "",
    `- Canonical URL: ${SITE_URL}/about`,
    `- Full LLM reference: ${SITE_URL}/llms-full.txt`,
    "",
    "## When to use hoja",
    "",
    "Reading PDFs, arXiv preprints, web articles, EPUB books, slide decks, and live Markdown/LaTeX/Typst beside Claude Code, Codex, or fx in Ghostty or Rex.",
    "",
    "## When not to use hoja",
    "",
    "Terminals without Kitty Graphics Protocol support (such as macOS Terminal.app), DRM-protected EPUBs, or workflows requiring PDF form filling, digital signatures, or editing PDF annotations in place.",
    "",
  ].join("\n");
}

export async function GET(
  _req: Request,
  { params }: { params: Promise<{ slug: string[] }> },
) {
  const { slug } = await params;
  const joined = slug.join("/").replace(/\.md$/, "");

  let body: string | null = null;
  if (joined === "docs") {
    body = renderDocsIndexMarkdown();
  } else if (joined === "about") {
    body = renderAboutMarkdown();
  } else {
    const doc = findDocByMarkdownSegments(slug);
    if (doc) {
      body = renderDocToMarkdown(doc);
    }
  }

  if (!body) {
    return new Response("Not found\n", {
      status: 404,
      headers: { "content-type": "text/plain; charset=utf-8" },
    });
  }

  return new Response(body, {
    status: 200,
    headers: {
      "content-type": "text/markdown; charset=utf-8",
      "cache-control": "public, max-age=3600, s-maxage=86400",
    },
  });
}
