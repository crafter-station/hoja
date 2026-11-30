import { DOCS_PAGES } from "./docs-pages";
import { INTEGRATION_PAGES } from "./integrations";
import { CHANGELOG_DOC, COMPARE_DOC, OKLAB_DOC } from "./pillars";
import { PLAYBOOK_PAGES } from "./playbooks";
import { type EditorialDoc, renderDocToMarkdown } from "./types";

export { DOCS_PAGES, INTEGRATION_PAGES, PLAYBOOK_PAGES };
export { CHANGELOG_DOC, COMPARE_DOC, OKLAB_DOC, renderDocToMarkdown };
export type { EditorialDoc };

export function findDocByMarkdownSegments(
  segments: string[],
): EditorialDoc | null {
  const joined = segments.join("/").replace(/\.md$/, "");
  if (joined === "compare") return COMPARE_DOC;
  if (joined === "engineering/oklab") return OKLAB_DOC;
  if (joined === "changelog") return CHANGELOG_DOC;
  if (joined.startsWith("docs/playbooks/")) {
    const slug = joined.slice("docs/playbooks/".length);
    return PLAYBOOK_PAGES[slug] ?? null;
  }
  if (joined.startsWith("docs/")) {
    const slug = joined.slice("docs/".length);
    return DOCS_PAGES[slug] ?? null;
  }
  if (joined.startsWith("integrations/")) {
    const slug = joined.slice("integrations/".length);
    return INTEGRATION_PAGES[slug] ?? null;
  }
  return null;
}
