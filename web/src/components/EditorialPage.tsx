import type { ContentBlock, EditorialDoc } from "@/lib/content/types";
import {
  DOCS_SUBROUTES,
  INTEGRATION_ROUTES,
  PLAYBOOK_ROUTES,
} from "@/lib/routes";
import { buildTechArticleGraph } from "@/lib/seo";
import Link from "next/link";
import DocsCopyBlock from "./DocsCopyBlock";
import { SiteFooter } from "./SiteFooter";
import { SiteHeader } from "./SiteHeader";

function RenderBlock({ block }: { block: ContentBlock }) {
  switch (block.type) {
    case "p":
      return <p className="docs-p">{block.text}</p>;
    case "list":
      return (
        <ul className="docs-list">
          {block.items.map((item) => (
            <li key={item.lead ?? item.text.slice(0, 32)}>
              {item.lead ? <strong>{item.lead}: </strong> : null}
              {item.text}
            </li>
          ))}
        </ul>
      );
    case "code":
      return (
        <DocsCopyBlock
          code={block.code.trim()}
          label={block.label}
          lang={block.lang ?? "shell"}
        />
      );
    case "prompt":
      return (
        <div className="docs-card landing-prompt-card">
          <p className="docs-card-label">
            <span>{block.title}</span>
            <span>paste to agent</span>
          </p>
          <blockquote className="landing-prompt-quote">
            &ldquo;{block.prompt}&rdquo;
          </blockquote>
          <DocsCopyBlock
            label="runs underneath"
            code={block.runs.trim()}
            lang="shell"
          />
        </div>
      );
    case "table":
      return (
        <div className="docs-table-wrap">
          <table className="docs-table">
            <thead>
              <tr>
                {block.headers.map((header) => (
                  <th key={header}>{header}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {block.rows.map((row) => (
                <tr key={row.join("|")}>
                  {row.map((cell, idx) => (
                    <td key={`${idx}-${cell.slice(0, 16)}`}>{cell}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    case "callout":
      return (
        <div className="docs-callout" data-tone={block.tone ?? "note"}>
          <span className="docs-callout-tag">{block.tag}</span>
          <div className="docs-callout-body">{block.text}</div>
        </div>
      );
    case "cards":
      return (
        <div className="docs-grid-2">
          {block.items.map((card) => (
            <div className="docs-card" key={card.label}>
              <p className="docs-card-label">
                <span>{card.label}</span>
                {card.tag ? <span>{card.tag}</span> : null}
              </p>
              <p className="docs-p">{card.body}</p>
            </div>
          ))}
        </div>
      );
  }
}

export function EditorialPage({
  doc,
  navMode = "docs",
}: {
  doc: EditorialDoc;
  navMode?: "docs" | "integrations" | "standalone";
}) {
  const fullHeadline = doc.titleEmphasis
    ? `${doc.title} ${doc.titleEmphasis}`
    : doc.title;

  const graph = buildTechArticleGraph({
    path: doc.path,
    title: doc.metaTitle,
    headline: fullHeadline,
    description: doc.description,
    breadcrumbs: [...doc.breadcrumbs],
  });

  return (
    <main className="docs-main">
      <script
        type="application/ld+json"
        // biome-ignore lint/security/noDangerouslySetInnerHtml: static verified JSON-LD schema
        dangerouslySetInnerHTML={{ __html: JSON.stringify(graph) }}
      />

      <SiteHeader />

      <div className="docs-shell">
        <header className="docs-hero">
          <nav className="subpage-breadcrumb" aria-label="Breadcrumb">
            {doc.breadcrumbs.map((crumb, idx) => (
              <span key={crumb.path}>
                {idx > 0 ? " / " : null}
                {idx === doc.breadcrumbs.length - 1 ? (
                  <span>{crumb.name}</span>
                ) : (
                  <Link href={crumb.path}>{crumb.name}</Link>
                )}
              </span>
            ))}
          </nav>

          <p className="eyebrow">{doc.eyebrow}</p>
          <h1 className="chapter-title docs-title">
            {doc.title}{" "}
            {doc.titleEmphasis ? <em>{doc.titleEmphasis}</em> : null}
          </h1>
          <p className="docs-lead docs-hero-lead">{doc.lead}</p>
          <div className="docs-badge-row">
            {doc.badges.map((badge, idx) => (
              <span
                key={badge}
                className={
                  idx === doc.badges.length - 1
                    ? "docs-badge docs-badge-accent"
                    : "docs-badge"
                }
              >
                {badge}
              </span>
            ))}
            <a href={doc.markdownPath} className="docs-badge">
              View .md
            </a>
          </div>
        </header>

        <div className="docs-layout">
          <aside className="docs-toc" aria-label="Page navigation">
            <p className="docs-toc-title">On this page</p>
            <ul className="docs-toc-list">
              {doc.sections.map((section) => (
                <li key={section.id}>
                  <a href={`#${section.id}`}>{section.title}</a>
                </li>
              ))}
            </ul>

            {navMode === "docs" ? (
              <>
                <div className="docs-toc-group">
                  <p className="docs-toc-title">Guides</p>
                  <ul className="docs-toc-list">
                    <li>
                      <Link
                        href="/docs"
                        aria-current={doc.path === "/docs" ? "page" : undefined}
                      >
                        Quick start
                      </Link>
                    </li>
                    {DOCS_SUBROUTES.map((route) => (
                      <li key={route.path}>
                        <Link
                          href={route.path}
                          aria-current={
                            doc.path === route.path ? "page" : undefined
                          }
                        >
                          {route.label}
                        </Link>
                      </li>
                    ))}
                  </ul>
                </div>

                <div className="docs-toc-group">
                  <p className="docs-toc-title">Playbooks</p>
                  <ul className="docs-toc-list">
                    {PLAYBOOK_ROUTES.map((route) => (
                      <li key={route.path}>
                        <Link
                          href={route.path}
                          aria-current={
                            doc.path === route.path ? "page" : undefined
                          }
                        >
                          {route.label}
                        </Link>
                      </li>
                    ))}
                  </ul>
                </div>
              </>
            ) : null}

            {navMode === "integrations" ? (
              <div className="docs-toc-group">
                <p className="docs-toc-title">Integrations</p>
                <ul className="docs-toc-list">
                  {INTEGRATION_ROUTES.map((route) => (
                    <li key={route.path}>
                      <Link
                        href={route.path}
                        aria-current={
                          doc.path === route.path ? "page" : undefined
                        }
                      >
                        {route.label}
                      </Link>
                    </li>
                  ))}
                </ul>
              </div>
            ) : null}
          </aside>

          <article className="docs-content">
            {doc.sections.map((section) => (
              <section
                className="docs-section"
                id={section.id}
                aria-labelledby={`${section.id}-title`}
                key={section.id}
              >
                <p className="docs-kicker">{section.kicker}</p>
                <h2 className="docs-h2" id={`${section.id}-title`}>
                  {section.title}{" "}
                  {section.emphasis ? <em>{section.emphasis}</em> : null}
                </h2>
                {section.lead ? (
                  <p className="docs-lead">{section.lead}</p>
                ) : null}
                {section.blocks.map((block, idx) => (
                  <RenderBlock key={`${section.id}-${idx}`} block={block} />
                ))}
              </section>
            ))}

            {doc.prev || doc.next ? (
              <nav className="subpage-pager" aria-label="Adjacent guides">
                {doc.prev ? (
                  <Link href={doc.prev.path} className="subpage-pager-link">
                    <span className="subpage-pager-dir">← Previous</span>
                    <span className="subpage-pager-label">
                      {doc.prev.label}
                    </span>
                  </Link>
                ) : null}
                {doc.next ? (
                  <Link href={doc.next.path} className="subpage-pager-link">
                    <span className="subpage-pager-dir">Next →</span>
                    <span className="subpage-pager-label">
                      {doc.next.label}
                    </span>
                  </Link>
                ) : null}
              </nav>
            ) : null}
          </article>
        </div>

        <SiteFooter markdownPath={doc.markdownPath} />
      </div>
    </main>
  );
}
