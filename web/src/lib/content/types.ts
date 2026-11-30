import { SITE_URL, VERSION } from "../site-copy";

export type ContentBlock =
  | { type: "p"; text: string }
  | { type: "list"; items: readonly { lead?: string; text: string }[] }
  | { type: "code"; label?: string; lang?: string; code: string }
  | { type: "prompt"; title: string; prompt: string; runs: string }
  | {
      type: "table";
      headers: readonly string[];
      rows: readonly (readonly string[])[];
    }
  | {
      type: "callout";
      tone?: "note" | "tip" | "warn";
      tag: string;
      text: string;
    }
  | {
      type: "cards";
      items: readonly { label: string; tag?: string; body: string }[];
    };

export interface EditorialSection {
  id: string;
  kicker: string;
  title: string;
  emphasis?: string;
  lead?: string;
  blocks: readonly ContentBlock[];
}

export interface EditorialDoc {
  slug: string;
  path: string;
  markdownPath: string;
  eyebrow: string;
  title: string;
  titleEmphasis?: string;
  metaTitle: string;
  description: string;
  lead: string;
  badges: readonly string[];
  breadcrumbs: readonly { name: string; path: string }[];
  sections: readonly EditorialSection[];
  prev?: { label: string; path: string };
  next?: { label: string; path: string };
}

export function renderDocToMarkdown(doc: EditorialDoc): string {
  const lines: string[] = [];
  const fullTitle = doc.titleEmphasis
    ? `${doc.title} ${doc.titleEmphasis}`
    : doc.title;

  lines.push(`# ${fullTitle}`);
  lines.push("");
  lines.push(`> ${doc.lead}`);
  lines.push("");
  lines.push(`- Canonical URL: ${SITE_URL}${doc.path}`);
  lines.push(`- Version: ${VERSION}`);
  lines.push("");

  for (const section of doc.sections) {
    const secTitle = section.emphasis
      ? `${section.title} ${section.emphasis}`
      : section.title;
    lines.push(`## ${secTitle}`);
    lines.push("");
    if (section.lead) {
      lines.push(section.lead);
      lines.push("");
    }
    for (const block of section.blocks) {
      switch (block.type) {
        case "p":
          lines.push(block.text);
          lines.push("");
          break;
        case "list":
          for (const item of block.items) {
            lines.push(
              item.lead ? `- **${item.lead}**: ${item.text}` : `- ${item.text}`,
            );
          }
          lines.push("");
          break;
        case "code":
          lines.push(`\`\`\`${block.lang ?? "sh"}`);
          lines.push(block.code.trim());
          lines.push("```");
          lines.push("");
          break;
        case "prompt":
          lines.push(`### Prompt: ${block.title}`);
          lines.push("");
          lines.push(`> "${block.prompt}"`);
          lines.push("");
          lines.push("```sh");
          lines.push(block.runs.trim());
          lines.push("```");
          lines.push("");
          break;
        case "table":
          lines.push(`| ${block.headers.join(" | ")} |`);
          lines.push(`| ${block.headers.map(() => "---").join(" | ")} |`);
          for (const row of block.rows) {
            lines.push(`| ${row.join(" | ")} |`);
          }
          lines.push("");
          break;
        case "callout":
          lines.push(`**${block.tag}:** ${block.text}`);
          lines.push("");
          break;
        case "cards":
          for (const card of block.items) {
            lines.push(`- **${card.label}**: ${card.body}`);
          }
          lines.push("");
          break;
      }
    }
  }

  return `${lines.join("\n").trimEnd()}\n`;
}
