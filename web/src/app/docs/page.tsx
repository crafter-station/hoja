import DocsCopyBlock from "@/components/DocsCopyBlock";
import { SiteFooter } from "@/components/SiteFooter";
import { SiteHeader } from "@/components/SiteHeader";
import { DOCS_SUBROUTES, PLAYBOOK_ROUTES } from "@/lib/routes";
import { buildPageMetadata } from "@/lib/seo";
import { AGENT_SKILL_INSTALL_CMD } from "@/lib/site-commands";
import { ENTITY_IDS, LAST_MODIFIED, SITE_URL, VERSION } from "@/lib/site-copy";
import Link from "next/link";
import type { ReactNode } from "react";

const DOCS_PAGE_ID = `${SITE_URL}/docs#page`;
const DOCS_BREADCRUMB_ID = `${SITE_URL}/docs#breadcrumb`;

const DOCS_DESCRIPTION =
  "Start your first five-minute study session with hoja v0.2.3: open PDFs, arXiv papers, web articles, EPUBs, Typst, and Mermaid/Graphviz diagrams, connect Claude Code, Codex, or fx, and export to Obsidian.";

const DOCS_GRAPH = {
  "@context": "https://schema.org",
  "@graph": [
    {
      "@type": "TechArticle",
      "@id": DOCS_PAGE_ID,
      headline: "hoja documentation: your first session in five minutes",
      name: "Documentation | hoja",
      description: DOCS_DESCRIPTION,
      url: `${SITE_URL}/docs`,
      inLanguage: "en",
      isPartOf: { "@id": ENTITY_IDS.website },
      mainEntityOfPage: { "@id": DOCS_PAGE_ID },
      about: { "@id": ENTITY_IDS.app },
      breadcrumb: { "@id": DOCS_BREADCRUMB_ID },
      author: { "@id": ENTITY_IDS.person },
      publisher: { "@id": ENTITY_IDS.organization },
      version: VERSION,
      dateModified: LAST_MODIFIED,
      dependencies:
        "macOS or Linux terminal with Kitty Graphics Protocol and OSC 10/11 support",
    },
    {
      "@type": "BreadcrumbList",
      "@id": DOCS_BREADCRUMB_ID,
      itemListElement: [
        {
          "@type": "ListItem",
          position: 1,
          name: "hoja",
          item: SITE_URL,
        },
        {
          "@type": "ListItem",
          position: 2,
          name: "Docs",
          item: `${SITE_URL}/docs`,
        },
      ],
    },
  ],
};

export const metadata = buildPageMetadata({
  title: "Documentation",
  description: DOCS_DESCRIPTION,
  path: "/docs",
  type: "article",
  ogImage: `/api/og?title=${encodeURIComponent("Your first session in five minutes.")}&eyebrow=${encodeURIComponent(`DOCUMENTATION · v${VERSION}`)}`,
  ogAlt: "hoja Documentation",
});

const TOC = [
  { id: "first-session", label: "First 5-min session" },
  { id: "guides-hub", label: "Deep guides & playbooks" },
  { id: "quick-start", label: "Quick start" },
  { id: "arxiv", label: "arXiv reading desk" },
  { id: "pdf", label: "PDFs, articles, books" },
  { id: "watch", label: "Live LaTeX and Markdown" },
  { id: "citations", label: "Link hints and citations" },
  { id: "handoff", label: "Equation handoff" },
  { id: "annotations", label: "Human and agent notes" },
  { id: "control-plane", label: "Stack search and control" },
  { id: "skills", label: "Teach your agent" },
  { id: "performance", label: "GPU scroll and perf" },
  { id: "controls", label: "Controls reference" },
  { id: "cli", label: "CLI reference" },
  { id: "storage", label: "Storage and security" },
];

function Code({
  code,
  label,
  lang,
}: {
  code: string;
  label?: string;
  lang?: string;
}) {
  return <DocsCopyBlock code={code.trim()} label={label} lang={lang} />;
}

function Key({ children }: { children: ReactNode }) {
  return <kbd>{children}</kbd>;
}

function Callout({
  tone = "note",
  tag,
  children,
}: {
  tone?: "note" | "tip" | "warn";
  tag: string;
  children: ReactNode;
}) {
  return (
    <div className="docs-callout" data-tone={tone}>
      <span className="docs-callout-tag">{tag}</span>
      <div className="docs-callout-body">{children}</div>
    </div>
  );
}

function Section({
  id,
  kicker,
  title,
  lead,
  children,
}: {
  id: string;
  kicker: string;
  title: ReactNode;
  lead?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="docs-section" id={id} aria-labelledby={`${id}-title`}>
      <p className="docs-kicker">{kicker}</p>
      <h2 className="docs-h2" id={`${id}-title`}>
        {title}
      </h2>
      {lead ? <p className="docs-lead">{lead}</p> : null}
      {children}
    </section>
  );
}

export default function DocsPage() {
  return (
    <main className="docs-main">
      <script
        type="application/ld+json"
        // biome-ignore lint/security/noDangerouslySetInnerHtml: static verified JSON-LD schema
        dangerouslySetInnerHTML={{ __html: JSON.stringify(DOCS_GRAPH) }}
      />

      <SiteHeader />

      <div className="docs-shell">
        <header className="docs-hero">
          <p className="eyebrow">Documentation · v{VERSION}</p>
          <h1 className="chapter-title docs-title">
            Your first session <em>in five minutes.</em>
          </h1>
          <p className="docs-lead docs-hero-lead">
            Install hoja, connect Claude Code, Codex, or fx via{" "}
            <code className="docs-inline-code">{AGENT_SKILL_INSTALL_CMD}</code>,
            open an arXiv paper, EPUB book, web article, or Typst file, follow
            citations without leaving your terminal, and export your annotated
            session to Obsidian. Everything below matches the shipped v{VERSION}{" "}
            binary.
          </p>
          <div className="docs-badge-row">
            <span className="docs-badge">MIT</span>
            <span className="docs-badge">macOS + Linux</span>
            <span className="docs-badge">Ghostty + Rex</span>
            <span className="docs-badge docs-badge-accent">v{VERSION}</span>
            <a href="/docs.md" className="docs-badge">
              View .md
            </a>
          </div>
        </header>

        <div className="docs-layout">
          <aside className="docs-toc" aria-label="On this page">
            <p className="docs-toc-title">On this page</p>
            <ul className="docs-toc-list">
              {TOC.map((item) => (
                <li key={item.id}>
                  <a href={`#${item.id}`}>{item.label}</a>
                </li>
              ))}
            </ul>
            <div className="docs-toc-group">
              <p className="docs-toc-title">Deep Guides</p>
              <ul className="docs-toc-list">
                {DOCS_SUBROUTES.map((route) => (
                  <li key={route.path}>
                    <Link href={route.path}>{route.label}</Link>
                  </li>
                ))}
              </ul>
            </div>
            <div className="docs-toc-group">
              <p className="docs-toc-title">Playbooks</p>
              <ul className="docs-toc-list">
                {PLAYBOOK_ROUTES.map((route) => (
                  <li key={route.path}>
                    <Link href={route.path}>{route.label}</Link>
                  </li>
                ))}
              </ul>
            </div>
          </aside>

          <article className="docs-content">
            <Section
              id="first-session"
              kicker="00 · Five-Minute Session"
              title={
                <>
                  Complete the full loop <em>once.</em>
                </>
              }
              lead="Instead of memorizing flags first, run the real end-to-end study loop: install, teach your agent, open a paper, follow a citation, ask for an annotated guide, and export to Obsidian."
            >
              <Code
                label="complete loop"
                code={`
# 1. Install hoja and verify graphics + libpdfium
curl -fsSL https://hoja.crafter.run/install.sh | sh
hoja setup
hoja doctor

# 2. Teach Claude Code, Codex, or fx how to drive hoja
${AGENT_SKILL_INSTALL_CMD}

# 3. Open a paper in a Ghostty or Rex split pane
hoja 1706.03762
# Inside hoja: press ; then uppercase A-Z to queue a cited paper in the background`}
              />
              <div className="docs-card landing-prompt-card">
                <p className="docs-card-label">
                  <span>Paste this to your coding agent</span>
                  <span>Claude Code · Codex · fx</span>
                </p>
                <blockquote className="landing-prompt-quote">
                  &ldquo;Inspect my active paper in hoja, check what I already
                  highlighted, add a color-coded study guide in your own layer
                  (claims amber, caveats rose underline, definitions mint, core
                  equations sky), and export our combined notes to Obsidian at
                  papers/attention.md.&rdquo;
                </blockquote>
                <Code
                  label="what the agent runs underneath"
                  code={`
hoja ctl peek --text
hoja annot ls --active --by human
hoja annot apply --active - --by fx --batch study-1 < marks.json
hoja annot export --active --obsidian --include-agent --output papers/attention.md`}
                />
              </div>

              <h3 className="docs-h3">Terminal compatibility</h3>
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th>Terminal</th>
                      <th>Status</th>
                      <th>Notes</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>Ghostty</td>
                      <td>Tested (primary)</td>
                      <td>
                        Native Kitty Graphics Protocol, OSC 10/11 theme sync,
                        OSC 52 handoff
                      </td>
                    </tr>
                    <tr>
                      <td>Rex</td>
                      <td>Tested (primary)</td>
                      <td>
                        Includes native Cmd+Shift+P Lua plugin via{" "}
                        <code>hoja rex install</code> and{" "}
                        <code>HOJA_ANCHOR</code> pairing
                      </td>
                    </tr>
                    <tr>
                      <td>tmux (inside Ghostty / Rex)</td>
                      <td>Tested</td>
                      <td>
                        Automatic APC passthrough wrapping; enable{" "}
                        <code>tmux set -g allow-passthrough on</code>
                      </td>
                    </tr>
                    <tr>
                      <td>Kitty / WezTerm / others</td>
                      <td>Not CI-tested yet</td>
                      <td>
                        Requires Kitty Graphics + OSC 10/11; run{" "}
                        <code>hoja doctor</code> inside your pane to verify
                      </td>
                    </tr>
                    <tr>
                      <td>macOS Terminal.app</td>
                      <td>Unsupported</td>
                      <td>
                        No Kitty Graphics Protocol; headless <code>--text</code>{" "}
                        / <code>--png</code> still work
                      </td>
                    </tr>
                  </tbody>
                </table>
              </div>
            </Section>

            <Section
              id="guides-hub"
              kicker="00b · Guides & Playbooks"
              title={
                <>
                  Focused guides <em>by job to be done.</em>
                </>
              }
              lead="Every topic below has its own dedicated URL and clean .md mirror for agents. The full single-page reference continues directly below."
            >
              <div className="landing-link-grid">
                {PLAYBOOK_ROUTES.map((route) => (
                  <Link
                    href={route.path}
                    className="docs-card landing-link-card"
                    key={route.path}
                  >
                    <p className="docs-card-label">
                      <span>Playbook</span>
                      <span>→</span>
                    </p>
                    <p className="landing-link-title">{route.label}</p>
                    <p className="docs-p">{route.description}</p>
                  </Link>
                ))}
              </div>
              <div className="landing-pill-grid" style={{ marginTop: "1rem" }}>
                {DOCS_SUBROUTES.map((route) => (
                  <Link
                    href={route.path}
                    className="landing-integration-pill"
                    key={route.path}
                  >
                    <span className="landing-integration-name">
                      {route.label}
                    </span>
                    <span className="landing-integration-desc">
                      {route.description}
                    </span>
                  </Link>
                ))}
              </div>
            </Section>
            <Section
              id="quick-start"
              kicker="01 · Install"
              title={
                <>
                  Quick start <em>and installation.</em>
                </>
              }
              lead="One script, one package manager, one checksum-verified PDF engine. Pick the channel you already trust and run the same two commands afterwards."
            >
              <Code
                label="install"
                code={`
# Shell installer, macOS and Linux prebuilt binary
curl -fsSL https://hoja.crafter.run/install.sh | sh

# Homebrew
brew install crafter-station/tap/hoja

# Cargo, from crates.io
cargo install hoja

# Bun, or npm install -g @crafter/hoja
bun add -g @crafter/hoja`}
              />
              <p className="docs-p">
                Then initialize the PDF engine and prove your terminal can host
                the reader:
              </p>
              <Code
                label="setup"
                code={`
hoja setup      # downloads and SHA-256 verifies pinned libpdfium into the cache dir
hoja doctor     # checks Kitty graphics, OSC 10/11 theme, libpdfium, tectonic, typst, tmux
hoja 1706.03762 # open Attention Is All You Need in your terminal theme`}
              />
              <div className="docs-grid-2">
                <div className="docs-card">
                  <p className="docs-card-label">You need</p>
                  <ul className="docs-list">
                    <li>
                      A terminal with the Kitty Graphics Protocol and OSC 10/11
                      theme queries. Ghostty and Rex are the tested pair.
                    </li>
                    <li>
                      macOS or Linux. macOS Terminal.app is not supported.
                    </li>
                    <li>
                      Optional: <code className="docs-inline-code">typst</code>{" "}
                      for Markdown math, Typst files, web articles, and EPUB
                      books, and{" "}
                      <code className="docs-inline-code">tectonic</code> for
                      TeX.
                    </li>
                  </ul>
                </div>
                <div className="docs-card">
                  <p className="docs-card-label">What setup buys you</p>
                  <ul className="docs-list">
                    <li>
                      A pinned{" "}
                      <code className="docs-inline-code">libpdfium</code>{" "}
                      downloaded once and verified by SHA-256.
                    </li>
                    <li>
                      Pixel-exact pages rendered through{" "}
                      <code className="docs-inline-code">pdfium-render</code>{" "}
                      (Apache/BSD, MIT compatible), not a Markdown conversion.
                    </li>
                    <li>
                      A clean{" "}
                      <code className="docs-inline-code">hoja doctor</code>{" "}
                      report before you open an issue.
                    </li>
                  </ul>
                </div>
              </div>
              <Callout tone="tip" tag="Tip">
                Run <code className="docs-inline-code">hoja setup</code> once
                per machine. Upgrades keep the same cache;{" "}
                <code className="docs-inline-code">hoja doctor</code> is the
                fastest way to see which optional tool is missing. Inside tmux,
                graphics passthrough wrapping is automatic, and{" "}
                <code className="docs-inline-code">hoja doctor</code> prints the
                one setting that can still block frames:{" "}
                <code className="docs-inline-code">
                  tmux set -g allow-passthrough on
                </code>
                .
              </Callout>
            </Section>

            <Section
              id="arxiv"
              kicker="02 · Research"
              title={
                <>
                  An arXiv reading desk <em>in one pane.</em>
                </>
              }
              lead="Pass one ID or twenty. Each document joins the repo stack, and the stack boots without rendering every page up front."
            >
              <Code
                label="twenty papers"
                code={`
hoja 2305.10601 1706.03762
hoja https://arxiv.org/abs/2305.10601`}
              />
              <p className="docs-p">
                Human titles are extracted from PDF metadata or page-1
                typography, so the switcher reads <em>Tree of Thoughts</em> and{" "}
                <em>Attention Is All You Need</em> instead of file hashes.
                Opening 20+ PDFs boots in about 450 ms because the stack is
                lazy.
              </p>
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Key</th>
                      <th scope="col">What it does</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>
                        <Key>b</Key>
                      </td>
                      <td>
                        Document switcher, which also opens a new document
                      </td>
                    </tr>
                    <tr>
                      <td>
                        <Key>&apos;</Key>
                      </td>
                      <td>Jump back to the last document you read</td>
                    </tr>
                    <tr>
                      <td>
                        <Key>H</Key> <Key>L</Key>
                      </td>
                      <td>Previous and next document in the stack</td>
                    </tr>
                    <tr>
                      <td>
                        <Key>[</Key> <Key>]</Key>
                      </td>
                      <td>Aliases for the same stack walk</td>
                    </tr>
                    <tr>
                      <td>
                        <Key>B</Key>
                      </td>
                      <td>
                        Wide rail: needs 140 columns, hides below 130 columns
                      </td>
                    </tr>
                    <tr>
                      <td>
                        <Key>F</Key>
                      </td>
                      <td>Search every open document and jump into a hit</td>
                    </tr>
                    <tr>
                      <td>
                        <Key>S</Key>
                      </td>
                      <td>
                        Side-by-side{" "}
                        <code className="docs-inline-code">2up</code> spread on
                        terminals at 160 columns or wider
                      </td>
                    </tr>
                    <tr>
                      <td>
                        <Key>T</Key>
                      </td>
                      <td>Read annotations across the whole stack</td>
                    </tr>
                    <tr>
                      <td>
                        <Key>x</Key>
                      </td>
                      <td>Close the current document</td>
                    </tr>
                  </tbody>
                </table>
              </div>
              <Callout tone="note" tag="Pane math">
                A narrow agent split is around 80 columns, so <Key>B</Key> hides
                there on purpose. Widen the reader pane past 140 columns and the
                rail returns. <Key>f</Key> plus auto-crop keeps the page legible
                when the rail is off.
              </Callout>
            </Section>

            <Section
              id="pdf"
              kicker="03 · Inputs"
              title={
                <>
                  PDFs, web articles, books, <em>Typst source.</em>
                </>
              }
              lead="hoja is not an arXiv viewer with extra steps. The same reader opens a 500 page book, a dark conference deck, a password-protected report, a remote PDF, a blog post, an EPUB novel, and a Typst file."
            >
              <Code
                label="open anything"
                code={`
hoja book.pdf                        # local file
hoja https://example.com/paper.pdf   # remote http(s) URL
hoja https://example.com/post        # web article, converted and compiled by Typst
hoja novel.epub                      # EPUB book, unpacked in memory
hoja notes.typ --watch               # Typst source, live reload on save
hoja secret.pdf --password 'hunter2' # encrypted PDF
export HOJA_PDF_PASSWORD='hunter2'   # or keep it out of shell history
hoja secret.pdf`}
              />
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Source</th>
                      <th scope="col">Pipeline</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>.pdf, arXiv ID, remote PDF</td>
                      <td>
                        pdfium over the Kitty Graphics Protocol, downloads
                        capped at 512 MiB
                      </td>
                    </tr>
                    <tr>
                      <td>http(s) article</td>
                      <td>
                        HTML to Markdown, then sandboxed Typst, cached with the
                        page title
                      </td>
                    </tr>
                    <tr>
                      <td>.epub</td>
                      <td>
                        Unpacked in memory, then the same sandboxed Typst
                        pipeline
                      </td>
                    </tr>
                    <tr>
                      <td>.typ</td>
                      <td>
                        <code className="docs-inline-code">
                          typst compile --root
                        </code>{" "}
                        on the source itself
                      </td>
                    </tr>
                    <tr>
                      <td>.md and .tex</td>
                      <td>cmarker plus mitex, and tectonic</td>
                    </tr>
                  </tbody>
                </table>
              </div>
              <ul className="docs-list">
                <li>
                  <strong>Long books stay flat.</strong> A bounded 8 page LRU
                  page cache plus three double-buffered GPU strips mean a 500
                  page book keeps the same small working set as a 5 page memo.
                </li>
                <li>
                  <strong>White diagrams melt into your theme.</strong> Neutral
                  paper and ink move through a cached 64³ OKLab lightness LUT,
                  so a white-background Seaborn plot or a hairline rules diagram
                  blends into dark glass without turning hues inside out.
                </li>
                <li>
                  <strong>Dark and chromatic pages are left alone.</strong>{" "}
                  Full-bleed covers and colored slide decks are detected and
                  kept uncropped and unrecolored.
                </li>
                <li>
                  <strong>Mixed page sizes keep geometry.</strong> Covers,
                  landscape slides, and appendices render at their own
                  dimensions; auto-crop is computed per page-size group.
                </li>
                <li>
                  <strong>Remote PDFs are validated, not trusted.</strong> The
                  download must start with{" "}
                  <code className="docs-inline-code">%PDF-</code> and is capped
                  at 512 MiB before it reaches the renderer.
                </li>
                <li>
                  <strong>Articles arrive as clean Markdown.</strong>{" "}
                  <code className="docs-inline-code">defuddle</code> runs when
                  it is on <code className="docs-inline-code">PATH</code>.
                  Otherwise a built-in, pure-Rust HTML extractor takes over. Set{" "}
                  <code className="docs-inline-code">HOJA_DEFUDDLE=0</code> to
                  always use the built-in path.
                </li>
                <li>
                  <strong>EPUB books are unpacked defensively.</strong> Zip
                  bombs, zip slip paths, XML entity tricks, and DRM-protected
                  files are rejected before anything renders.
                </li>
              </ul>
              <Callout tone="note" tag="Sandbox">
                Articles and EPUB books compile through a scratch directory with{" "}
                <code className="docs-inline-code">--root</code>, page content
                is never injected as raw Typst (
                <code className="docs-inline-code">raw-typst: false</code>), and
                math passes through a MiTeX guard.
              </Callout>
              <Code
                label="adjust the page"
                code={`
hoja document.pdf        # then: f fit, m crop, p theme, c single page`}
              />
              <Callout tone="warn" tag="Passwords">
                <code className="docs-inline-code">--password</code> is read
                from the flag or{" "}
                <code className="docs-inline-code">HOJA_PDF_PASSWORD</code> and
                used in memory only. hoja never writes it to a cache file, a
                stack entry, or a log line.
              </Callout>
            </Section>

            <Section
              id="watch"
              kicker="04 · Author"
              title={
                <>
                  Live LaTeX and Markdown, <em>scroll intact.</em>
                </>
              }
              lead="Write the source in one pane, read the typeset page in the other. Reloads keep your reading position instead of jumping to page one."
            >
              <Code
                label="watch"
                code={`
hoja notes.md --watch   # typst + cmarker + mitex, about 100 ms warm
hoja paper.tex --watch  # tectonic
hoja notes.typ --watch  # typst compile --root, reload on save
hoja document.pdf --watch`}
              />
              <p className="docs-p">
                Markdown compiles with{" "}
                <code className="docs-inline-code">$...$</code> and{" "}
                <code className="docs-inline-code">$$...$$</code> math through
                Typst using <code className="docs-inline-code">cmarker</code>{" "}
                and <code className="docs-inline-code">mitex</code>. TeX
                compiles through{" "}
                <code className="docs-inline-code">tectonic</code>, Typst files
                compile directly with{" "}
                <code className="docs-inline-code">--root</code>, and a local
                PDF can also be watched and reloaded live.
              </p>
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Source</th>
                      <th scope="col">Compiler</th>
                      <th scope="col">Warm reload</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>.md with math</td>
                      <td>typst + cmarker + mitex</td>
                      <td>about 100 ms</td>
                    </tr>
                    <tr>
                      <td>.tex</td>
                      <td>tectonic</td>
                      <td>incremental</td>
                    </tr>
                    <tr>
                      <td>.typ</td>
                      <td>typst compile --root</td>
                      <td>on save</td>
                    </tr>
                    <tr>
                      <td>.pdf</td>
                      <td>none, reloads the file</td>
                      <td>immediate</td>
                    </tr>
                  </tbody>
                </table>
              </div>
              <Callout tone="tip" tag="Doctor">
                <code className="docs-inline-code">hoja doctor</code> reports
                whether <code className="docs-inline-code">typst</code> and{" "}
                <code className="docs-inline-code">tectonic</code> are on your{" "}
                <code className="docs-inline-code">PATH</code>. Missing
                compilers only cost you the source front doors, never PDF
                reading.
              </Callout>
            </Section>

            <Section
              id="citations"
              kicker="05 · Citations"
              title={
                <>
                  Follow citations <em>without leaving the stack.</em>
                </>
              }
              lead="A paper cites another paper, and you want it open, not in a browser tab. Press the semicolon, pick a chip, and hoja adds the target to the same reading stack."
            >
              <Code
                label="link hints"
                code={`
;          # label every visible link and arXiv:YYMM.NNNNN mention
a          # open the labeled target in place
A          # or Shift+Click / Alt+Click: fetch it in the background`}
              />
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Chip</th>
                      <th scope="col">Target</th>
                      <th scope="col">Result</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>sky</td>
                      <td>internal jump: page, outline entry, footnote</td>
                      <td>jumps inside the current paper</td>
                    </tr>
                    <tr>
                      <td>mint</td>
                      <td>arXiv paper, PDF, or web article</td>
                      <td>
                        downloads in a background worker, then joins your stack
                      </td>
                    </tr>
                    <tr>
                      <td>amber</td>
                      <td>external web page</td>
                      <td>opens in your browser</td>
                    </tr>
                  </tbody>
                </table>
              </div>
              <ul className="docs-list">
                <li>
                  Lowercase labels and clicks open the target directly.
                  Uppercase labels, <Key>Shift</Key> + click, and <Key>Alt</Key>{" "}
                  + click fetch in the background so the page you are reading
                  keeps its frames.
                </li>
                <li>
                  When a background fetch lands unseen, the chip flips to a{" "}
                  <code className="docs-inline-code">1/2*</code> counter, the
                  same marker the stack uses for documents you have not opened
                  yet.
                </li>
                <li>
                  <Key>Backspace</Key> walks the history back, within one
                  document and across documents in the stack.
                </li>
              </ul>
              <Callout tone="tip" tag="Plain text">
                Citations written as plain text, like{" "}
                <code className="docs-inline-code">arXiv:1706.03762</code>, get
                a chip too. You do not need a PDF link annotation to jump from a
                reference list.
              </Callout>
            </Section>

            <Section
              id="handoff"
              kicker="06 · Handoff"
              title={
                <>
                  Hand an equation to <em>your coding agent.</em>
                </>
              }
              lead="Raw PDF text layers mangle fractions, radicals, and nested subscripts. hoja hands off the pixels instead, plus the text that intersects them."
            >
              <ul className="docs-list">
                <li>
                  Drag a <strong>SNIP</strong> box over any equation or figure.
                </li>
                <li>
                  Or press <Key>y</Key> / <Key>@</Key> to hand off the visible
                  portion of the center page in any tool mode.
                </li>
              </ul>
              <p className="docs-p">
                Both paths render at 2x density in crisp paper ink, extract
                intersecting text, and write a self-contained bundle. The
                full-page render is capped at 3600 px wide.
              </p>
              <Code
                label="handoff bundle"
                lang="text"
                code={`
~/.cache/hoja/handoff/<timestamp>-p<N>/
  region.png      # 2x crisp crop
  selection.md    # text that intersects the region
  meta.json       # page, rect, source document
  # older bundles are pruned past 50`}
              />
              <p className="docs-p">
                The absolute path of{" "}
                <code className="docs-inline-code">region.png</code> lands on
                your clipboard through OSC 52 plus{" "}
                <code className="docs-inline-code">pbcopy</code> on macOS. Paste
                it into <code className="docs-inline-code">fx</code>, Codex, or
                Claude Code, and the agent reads the exact equation.
              </p>
              <Code
                label="headless extraction"
                code={`
hoja document.pdf --text -p 4
hoja document.pdf --png -p 4 -o /tmp/page4.png --width 1800`}
              />
            </Section>

            <Section
              id="annotations"
              kicker="07 · Annotations"
              title={
                <>
                  Your notes and the agent&apos;s notes, <em>side by side.</em>
                </>
              }
              lead="One human layer that only the reader can write, plus one isolated JSON sidecar per agent. The two can never overwrite each other."
            >
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">File</th>
                      <th scope="col">Written by</th>
                      <th scope="col">Renders as</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>&lt;hash&gt;.json</td>
                      <td>the TUI only</td>
                      <td>solid marks</td>
                    </tr>
                    <tr>
                      <td>&lt;hash&gt;.&lt;agent&gt;.json</td>
                      <td>hoja annot --by &lt;agent&gt;</td>
                      <td>dashed underline, hollow badge</td>
                    </tr>
                    <tr>
                      <td>&lt;hash&gt;.md</td>
                      <td>drawer export</td>
                      <td>Markdown file</td>
                    </tr>
                    <tr>
                      <td>&lt;hash&gt;.lock</td>
                      <td>flock</td>
                      <td>write lock</td>
                    </tr>
                  </tbody>
                </table>
              </div>
              <p className="docs-h3">From the reader</p>
              <ul className="docs-list">
                <li>
                  <Key>Tab</Key> cycles SNIP, HL, and NOTE. <Key>s</Key>,{" "}
                  <Key>h</Key>, and <Key>a</Key> select them directly.
                </li>
                <li>
                  <Key>1</Key> to <Key>4</Key> pick amber, mint, sky, or rose.
                </li>
                <li>
                  HL selects text line by line and falls back to a box on scans.
                  NOTE opens a note prompt; a click drops a point note.
                </li>
                <li>
                  Click any mark to inspect it: <Key>e</Key> edit, <Key>d</Key>{" "}
                  delete, <Key>1</Key>-<Key>4</Key> recolor, <Key>y</Key> copy.
                </li>
                <li>
                  <Key>t</Key> or <Key>A</Key> opens the drawer. <Key>y</Key>{" "}
                  exports Markdown beside the layer JSON; up to 32 KiB is copied
                  straight to the clipboard, larger exports copy the file path.
                </li>
                <li>
                  <Key>v</Key> toggles the agent layer. <Key>T</Key> shows
                  annotations across the whole stack. <Key>k</Key> in the drawer
                  promotes an agent mark into your notes.
                </li>
              </ul>
              <p className="docs-h3">From the agent pane</p>
              <Code
                label="agent annotations"
                code={`
hoja annot ls paper.pdf --by human
hoja annot add paper.pdf --by fx -p 3 --match "scaled dot-product attention" --color mint
hoja annot add paper.pdf --by fx -p 5 --rect 0.12,0.30,0.68,0.42 --color sky --note "core equation"
hoja annot note paper.pdf 7 "revisit the ablation" --by fx
hoja annot rm paper.pdf 6 7 --by fx
hoja annot clear paper.pdf --by fx     # drop that agent layer only
hoja annot clear paper.pdf --by agent  # safe reset for every agent layer`}
              />
              <Code
                label="atomic batch"
                code={`
hoja annot apply paper.pdf - --by fx --batch study-1 <<'JSON'
[
  {"op": "add", "page": 1, "match": "scholarly works", "color": "rose", "style": "underline"},
  {"op": "note", "page": 1, "match": "Google Brain", "occurrence": 1, "note": "industry lab", "color": "mint"},
  {"op": "add", "page": 5, "rect": [0.12, 0.30, 0.68, 0.42], "color": "sky", "note": "core equation"}
]
JSON`}
              />
              <p className="docs-p">
                A batch is all or nothing: the first failing item aborts the run
                with its 0-based index and writes nothing. Add{" "}
                <code className="docs-inline-code">--dry-run</code> to resolve
                every mark without touching disk.
              </p>
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Exit</th>
                      <th scope="col">Meaning</th>
                      <th scope="col">Fix</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>3</td>
                      <td>no_match or no_live_reader</td>
                      <td>
                        read the printed candidates and tighten the phrase
                      </td>
                    </tr>
                    <tr>
                      <td>4</td>
                      <td>ambiguous</td>
                      <td>retry with --occurrence K, or mark all with --all</td>
                    </tr>
                  </tbody>
                </table>
              </div>
              <p className="docs-h3">Export a literature note</p>
              <Code
                label="obsidian export"
                code={`
hoja annot export paper.pdf --obsidian -o papers/attention.md
hoja annot export --active --obsidian --include-agent -o lit-note.md
hoja annot export paper.pdf --obsidian          # print the note to stdout`}
              />
              <p className="docs-p">
                The note carries YAML frontmatter with the title, the document
                key, and the export date. Quotes and notes group by page, and
                text is escaped so brackets, pipes, and hashes stay literal in
                Obsidian. <code className="docs-inline-code">-o</code> writes a
                private <code className="docs-inline-code">0600</code> file
                atomically and refuses to replace an existing note without{" "}
                <code className="docs-inline-code">--force</code>.
              </p>
              <Callout tone="warn" tag="Human layer">
                The CLI rejects{" "}
                <code className="docs-inline-code">--by human</code>. Only the
                TUI writes the human layer, and{" "}
                <code className="docs-inline-code">rm</code> or{" "}
                <code className="docs-inline-code">note</code> touch only the
                caller&apos;s own layer, so an agent cannot edit or delete your
                work.
              </Callout>
            </Section>

            <Section
              id="control-plane"
              kicker="08 · Control"
              title={
                <>
                  One reader, many documents, <em>no stolen focus.</em>
                </>
              }
              lead="Every repo gets a stack. Any pane can push a document into the running reader, switch it, search across all of it, or read the visible page without moving it."
            >
              <Code
                label="rex plugin"
                code={`
hoja rex install    # writes lua/hoja/init.lua and registers it in ~/.config/rex/init.lua
hoja rex uninstall`}
              />
              <p className="docs-p">
                Press <Key>Cmd</Key> + <Key>Shift</Key> + <Key>P</Key> and type{" "}
                <em>Hoja</em>: Open PDF / Paper / File, Open Side-by-Side (New
                Split), Watch File (Live LaTeX / Markdown), Open arXiv Paper or
                PDF URL, Switch Document, and Doctor. Readers launched from Rex
                export <code className="docs-inline-code">HOJA_ANCHOR</code>{" "}
                with the spawning pane id, so{" "}
                <code className="docs-inline-code">hoja ctl open</code> finds
                that reader instead of spawning a duplicate split.
              </p>
              <Code
                label="control plane"
                code={`
hoja ctl ls                          # live readers, pid, stack, active title
hoja ctl status                      # stack, anchor block, doc count
hoja ctl open ./related-paper.pdf    # add in the background, no focus stolen
hoja ctl open 1706.03762 --focus -p 3 --find "attention"
hoja ctl switch 2                    # 1-based index or title substring
hoja ctl goto --page 7 --y 0.25
hoja ctl peek --text                 # read the visible page without moving it
hoja ctl peek --png -o /tmp/visible.png
hoja ctl search "scaled dot-product" # search every open document in the stack
hoja ctl search "ablation" --limit 10 --json
hoja ctl close 2`}
              />
              <p className="docs-p">
                <Key>F</Key> gives the human the same index inside the reader:{" "}
                <Key>Enter</Key> jumps into a hit in another document and{" "}
                <Key>Backspace</Key> returns. Agents get the JSON reply instead,
                with document title, page, and snippet per hit, plus{" "}
                <code className="docs-inline-code">truncated</code> and{" "}
                <code className="docs-inline-code">searched_docs</code> when the
                stack was too large for one control frame.
              </p>
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Resolver</th>
                      <th scope="col">Behavior</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>--pid</td>
                      <td>Target one reader process</td>
                    </tr>
                    <tr>
                      <td>--block</td>
                      <td>Target the pane block id exported by Rex</td>
                    </tr>
                    <tr>
                      <td>default</td>
                      <td>
                        Current directory, then repo root, then most recently
                        focused reader
                      </td>
                    </tr>
                    <tr>
                      <td>--json</td>
                      <td>Stable registry payload for scripts</td>
                    </tr>
                  </tbody>
                </table>
              </div>
            </Section>

            <Section
              id="skills"
              kicker="09 · Agents"
              title={
                <>
                  Teach your coding agent <em>the whole surface.</em>
                </>
              }
              lead="hoja ships its own playbooks inside the binary, so every install channel serves skills that match the installed version."
            >
              <Code
                label="skills"
                code={`
npx skills add crafter-station/hoja
hoja skills list
hoja skills get core
hoja skills get core --full
hoja skills get annotate
hoja skills get rex`}
              />
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Skill</th>
                      <th scope="col">Covers</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>core</td>
                      <td>
                        Headless text and PNG extraction, annotation workflows,
                        control plane, and troubleshooting.{" "}
                        <code className="docs-inline-code">--full</code> appends
                        every flag, payload, and exit code.
                      </td>
                    </tr>
                    <tr>
                      <td>annotate</td>
                      <td>
                        Color coded study guides written into an agent layer
                      </td>
                    </tr>
                    <tr>
                      <td>rex</td>
                      <td>Driving a live reader beside an agent inside Rex</td>
                    </tr>
                  </tbody>
                </table>
              </div>
              <Callout tone="note" tag="Overrides">
                <code className="docs-inline-code">
                  hoja skills list --json
                </code>{" "}
                returns{" "}
                <code className="docs-inline-code">
                  [&#123;&quot;name&quot;,&quot;description&quot;&#125;]
                </code>
                . Set <code className="docs-inline-code">HOJA_SKILLS_DIR</code>{" "}
                to add or override{" "}
                <code className="docs-inline-code">&lt;name&gt;/SKILL.md</code>{" "}
                skills at runtime without rebuilding.
              </Callout>
            </Section>

            <Section
              id="performance"
              kicker="10 · Perf"
              title={
                <>
                  100+ FPS scroll, <em>one texture.</em>
                </>
              }
              lead="No page re-rasterization while you scroll. Geometry moves instantly, rasters arrive from a bounded cache, and the active strip slides on the GPU."
            >
              <p className="docs-p">
                Held <Key>Space</Key>, <Key>PageDown</Key>, <Key>PageUp</Key>,{" "}
                <Key>g</Key>, or <Key>G</Key> repeats inside a short burst are
                deferred: hoja skips the intermediate PDFium renders and
                rasterizes once when scrolling settles, so a fast pager does not
                queue a page you already passed.
              </p>
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Layer</th>
                      <th scope="col">Job</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>StripLayout</td>
                      <td>
                        Point geometry for the whole document, so scroll offsets
                        and page dividers are instant
                      </td>
                    </tr>
                    <tr>
                      <td>LRU PageCache</td>
                      <td>
                        Bounded 8 page raster cache shared across the stack
                      </td>
                    </tr>
                    <tr>
                      <td>GPU strips</td>
                      <td>
                        Double-buffered 3x strips pre-composited off the UI
                        thread, then slid with Kitty{" "}
                        <code className="docs-inline-code">a=p</code> crops in
                        about 0.05 ms per frame
                      </td>
                    </tr>
                  </tbody>
                </table>
              </div>
              <Code
                label="perf HUD"
                code={`
hoja paper.pdf --perf   # start with the HUD on
hoja paper.pdf          # or press D inside the reader`}
              />
              <p className="docs-p">
                <Key>D</Key> toggles live FPS, frame time, and the Kitty
                transport tag. The tag tells you which path actually presented
                the frame:
              </p>
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Tag</th>
                      <th scope="col">Transport</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>gpu</td>
                      <td>Pre-composited strip placed with an a=p crop</td>
                    </tr>
                    <tr>
                      <td>shm</td>
                      <td>Shared memory image transfer</td>
                    </tr>
                    <tr>
                      <td>tmp</td>
                      <td>Temporary file transfer</td>
                    </tr>
                    <tr>
                      <td>dir</td>
                      <td>Direct inline transfer</td>
                    </tr>
                  </tbody>
                </table>
              </div>
            </Section>

            <Section
              id="controls"
              kicker="11 · Keys"
              title={
                <>
                  Complete controls <em>reference.</em>
                </>
              }
              lead="Dvorak-friendly by default, with j and k kept as aliases. Esc clears search or closes a modal and never quits."
            >
              <p className="docs-h3">Navigate</p>
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Key</th>
                      <th scope="col">Action</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>↑ ↓ / wheel (j k)</td>
                      <td>Smooth continuous pixel scroll</td>
                    </tr>
                    <tr>
                      <td>d / u</td>
                      <td>Half viewport down / up</td>
                    </tr>
                    <tr>
                      <td>Space / PageDown</td>
                      <td>Next page top</td>
                    </tr>
                    <tr>
                      <td>Shift+Space / PageUp / Shift+Tab</td>
                      <td>Current page top, then previous page</td>
                    </tr>
                    <tr>
                      <td>g / G (Home / End)</td>
                      <td>First / last page</td>
                    </tr>
                    <tr>
                      <td>← / →</td>
                      <td>
                        Horizontal pan when zoomed, else previous / next page
                      </td>
                    </tr>
                    <tr>
                      <td>Backspace</td>
                      <td>
                        Jump back after a link, outline entry, or cross-stack
                        search hit, across documents too
                      </td>
                    </tr>
                    <tr>
                      <td>[ / ] or H / L</td>
                      <td>Previous / next document in the stack</td>
                    </tr>
                    <tr>
                      <td>b / &apos;</td>
                      <td>
                        Document switcher (also opens a new document) / last
                        document
                      </td>
                    </tr>
                  </tbody>
                </table>
              </div>

              <p className="docs-h3">View</p>
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Key</th>
                      <th scope="col">Action</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>+ or = / - / 0</td>
                      <td>Zoom in / out / reset around the viewport center</td>
                    </tr>
                    <tr>
                      <td>f</td>
                      <td>Toggle fit-width / fit-page</td>
                    </tr>
                    <tr>
                      <td>m</td>
                      <td>Toggle auto-crop / full margins</td>
                    </tr>
                    <tr>
                      <td>p or i</td>
                      <td>Toggle OKLab theme / paper colors</td>
                    </tr>
                    <tr>
                      <td>c</td>
                      <td>Toggle continuous / single page</td>
                    </tr>
                    <tr>
                      <td>S</td>
                      <td>
                        Toggle the side-by-side 2up spread (needs 160 columns,
                        remembered per document)
                      </td>
                    </tr>
                    <tr>
                      <td>x</td>
                      <td>Close the current document</td>
                    </tr>
                    <tr>
                      <td>B</td>
                      <td>
                        Toggle the wide rail (140 columns, hides below 130)
                      </td>
                    </tr>
                    <tr>
                      <td>D</td>
                      <td>Toggle the live FPS and transport HUD</td>
                    </tr>
                  </tbody>
                </table>
              </div>

              <p className="docs-h3">Find and outline</p>
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Key</th>
                      <th scope="col">Action</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>/</td>
                      <td>
                        Full-text search with pixel highlights on visible pages
                      </td>
                    </tr>
                    <tr>
                      <td>n / N</td>
                      <td>Next / previous match</td>
                    </tr>
                    <tr>
                      <td>o</td>
                      <td>Outline modal with live filter</td>
                    </tr>
                    <tr>
                      <td>F</td>
                      <td>
                        Search every open document in the stack, Enter to jump
                      </td>
                    </tr>
                    <tr>
                      <td>;</td>
                      <td>
                        Label links and arXiv mentions: a-z opens, A-Z fetches
                        in the background
                      </td>
                    </tr>
                    <tr>
                      <td>Esc</td>
                      <td>Clear search or close the modal. Never quits</td>
                    </tr>
                  </tbody>
                </table>
              </div>

              <p className="docs-h3">Tools and annotations</p>
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Key</th>
                      <th scope="col">Action</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>Tab</td>
                      <td>Cycle tool mode SNIP / HL / NOTE</td>
                    </tr>
                    <tr>
                      <td>s / h / a</td>
                      <td>Select Snip / Highlight / Note</td>
                    </tr>
                    <tr>
                      <td>1 2 3 4</td>
                      <td>Color amber / mint / sky / rose</td>
                    </tr>
                    <tr>
                      <td>drag</td>
                      <td>
                        SNIP hands off a 2x PNG, HL selects lines, NOTE opens a
                        prompt
                      </td>
                    </tr>
                    <tr>
                      <td>click</td>
                      <td>
                        Inspect a mark, follow a link, or drop a point note in
                        NOTE mode
                      </td>
                    </tr>
                    <tr>
                      <td>y / @</td>
                      <td>Hand off the visible viewport in any tool mode</td>
                    </tr>
                    <tr>
                      <td>t or A</td>
                      <td>Annotations drawer and Markdown export</td>
                    </tr>
                    <tr>
                      <td>v / T</td>
                      <td>
                        Toggle agent layer / show annotations across the stack
                      </td>
                    </tr>
                    <tr>
                      <td>?</td>
                      <td>Help overlay</td>
                    </tr>
                    <tr>
                      <td>q / Ctrl+C</td>
                      <td>
                        Quit and save position, view mode, zoom, fit, crop, and
                        ink
                      </td>
                    </tr>
                  </tbody>
                </table>
              </div>

              <p className="docs-h3">Annotations drawer</p>
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Key</th>
                      <th scope="col">Action</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>↑ ↓ / j k, g / G</td>
                      <td>Move, first / last</td>
                    </tr>
                    <tr>
                      <td>Enter</td>
                      <td>Jump to the annotation</td>
                    </tr>
                    <tr>
                      <td>e</td>
                      <td>Edit the note</td>
                    </tr>
                    <tr>
                      <td>dd</td>
                      <td>Delete the mark (u undoes)</td>
                    </tr>
                    <tr>
                      <td>k</td>
                      <td>
                        Keep an agent mark by promoting it into your notes
                      </td>
                    </tr>
                    <tr>
                      <td>a</td>
                      <td>Filter by author</td>
                    </tr>
                    <tr>
                      <td>y</td>
                      <td>Export Markdown</td>
                    </tr>
                    <tr>
                      <td>/</td>
                      <td>Filter the list</td>
                    </tr>
                    <tr>
                      <td>Esc / t / q</td>
                      <td>Close the drawer</td>
                    </tr>
                  </tbody>
                </table>
              </div>
            </Section>

            <Section
              id="cli"
              kicker="12 · CLI"
              title={
                <>
                  Flag surface <em>and exit codes.</em>
                </>
              }
              lead="Everything below is available without the TUI, which is what makes hoja usable from an agent, a script, or a cron job."
            >
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Flag</th>
                      <th scope="col">Meaning</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>[SOURCE]...</td>
                      <td>
                        PDF path, http(s) PDF or article URL, arXiv ID or URL,
                        .typ, .epub, .tex, or .md file
                      </td>
                    </tr>
                    <tr>
                      <td>--paper</td>
                      <td>
                        Start in original paper colors instead of the theme
                      </td>
                    </tr>
                    <tr>
                      <td>-w, --watch</td>
                      <td>
                        Watch a local .tex, .md, .typ, or .pdf and reload live
                      </td>
                    </tr>
                    <tr>
                      <td>--password &lt;PASS&gt;</td>
                      <td>
                        Encrypted PDF password, falls back to HOJA_PDF_PASSWORD
                      </td>
                    </tr>
                    <tr>
                      <td>--text</td>
                      <td>
                        Print extracted text instead of opening the reader
                      </td>
                    </tr>
                    <tr>
                      <td>-p, --page &lt;PAGE&gt;</td>
                      <td>1-based page for --text or --png</td>
                    </tr>
                    <tr>
                      <td>--png</td>
                      <td>
                        Render one page to PNG instead of opening the reader
                      </td>
                    </tr>
                    <tr>
                      <td>-o, --output &lt;PATH&gt;</td>
                      <td>Output path, required by --png</td>
                    </tr>
                    <tr>
                      <td>--width &lt;PX&gt;</td>
                      <td>Target pixel width for --png, default 1600</td>
                    </tr>
                    <tr>
                      <td>--perf</td>
                      <td>Start with the live FPS and transport HUD enabled</td>
                    </tr>
                  </tbody>
                </table>
              </div>
              <p className="docs-p">
                <code className="docs-inline-code">--text</code> without{" "}
                <code className="docs-inline-code">--page</code> prints every
                page as <code className="docs-inline-code">--- page 1 ---</code>{" "}
                followed by that page text. With no source, hoja exits 1 and
                prints usage.
              </p>
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Exit</th>
                      <th scope="col">Meaning</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>0</td>
                      <td>Success</td>
                    </tr>
                    <tr>
                      <td>1</td>
                      <td>
                        Runtime error: bad color or style, missing pdfium,
                        unreadable file, invalid HOJA_DATA_DIR, reader rejected
                        the request, no source
                      </td>
                    </tr>
                    <tr>
                      <td>2</td>
                      <td>
                        Clap usage error: unknown flag, missing required flag
                      </td>
                    </tr>
                    <tr>
                      <td>3</td>
                      <td>no_match or no_live_reader</td>
                    </tr>
                    <tr>
                      <td>4</td>
                      <td>ambiguous, retry with --occurrence K</td>
                    </tr>
                  </tbody>
                </table>
              </div>
              <p className="docs-h3">hoja annot</p>
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Subcommand</th>
                      <th scope="col">Key flags</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>ls</td>
                      <td>
                        --by human / agent / &lt;slug&gt;, -p, --stack, --json,
                        --md
                      </td>
                    </tr>
                    <tr>
                      <td>add</td>
                      <td>
                        --by, --match / --from+--to / --rect, -p, --color,
                        --style, --note, --batch, --occurrence, --all, --dry-run
                      </td>
                    </tr>
                    <tr>
                      <td>apply</td>
                      <td>FILE or -, --by, --batch, --dry-run, --json</td>
                    </tr>
                    <tr>
                      <td>rm</td>
                      <td>ID..., --by</td>
                    </tr>
                    <tr>
                      <td>note</td>
                      <td>ID TEXT..., --by</td>
                    </tr>
                    <tr>
                      <td>clear</td>
                      <td>--by &lt;slug&gt; or --by agent, --batch</td>
                    </tr>
                    <tr>
                      <td>export</td>
                      <td>--obsidian, -o, --include-agent, --force, --json</td>
                    </tr>
                  </tbody>
                </table>
              </div>
              <Callout tone="note" tag="Targets">
                annot commands accept an explicit target, or{" "}
                <code className="docs-inline-code">--active</code> for the live
                reader in this directory, which is also the default when no
                target is given.{" "}
                <code className="docs-inline-code">annot ls --stack</code> reads
                every document in the repo stack.
              </Callout>
              <p className="docs-h3">hoja ctl</p>
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Subcommand</th>
                      <th scope="col">Key flags</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>ls</td>
                      <td>--json</td>
                    </tr>
                    <tr>
                      <td>status</td>
                      <td>--pid, --block, --json</td>
                    </tr>
                    <tr>
                      <td>open</td>
                      <td>TARGET, --focus, -p, --find, --by</td>
                    </tr>
                    <tr>
                      <td>switch</td>
                      <td>QUERY (1-based index or title substring)</td>
                    </tr>
                    <tr>
                      <td>close</td>
                      <td>[QUERY], defaults to the active document</td>
                    </tr>
                    <tr>
                      <td>goto</td>
                      <td>--page, --y, --doc</td>
                    </tr>
                    <tr>
                      <td>peek</td>
                      <td>--text or --png -o &lt;PATH&gt;</td>
                    </tr>
                    <tr>
                      <td>search</td>
                      <td>QUERY, --limit (1 to 200), --json</td>
                    </tr>
                  </tbody>
                </table>
              </div>
            </Section>

            <Section
              id="storage"
              kicker="13 · Trust"
              title={
                <>
                  Storage, privacy, <em>and file security.</em>
                </>
              }
              lead="Everything hoja remembers lives in your own user directories with restrictive permissions. There is no account, no upload, and no telemetry."
            >
              <div className="docs-table-wrap">
                <table className="docs-table">
                  <thead>
                    <tr>
                      <th scope="col">Data</th>
                      <th scope="col">macOS</th>
                      <th scope="col">Linux</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>Annotations</td>
                      <td>~/Library/Application Support/hoja/annotations/</td>
                      <td>~/.local/share/hoja/annotations/</td>
                    </tr>
                    <tr>
                      <td>Cache</td>
                      <td>~/Library/Caches/hoja</td>
                      <td>~/.cache/hoja</td>
                    </tr>
                    <tr>
                      <td>Web articles and EPUB</td>
                      <td>~/Library/Caches/hoja/url, epub</td>
                      <td>~/.cache/hoja/url, epub</td>
                    </tr>
                    <tr>
                      <td>Handoff bundles</td>
                      <td>~/Library/Caches/hoja/handoff</td>
                      <td>~/.cache/hoja/handoff</td>
                    </tr>
                    <tr>
                      <td>Stacks and sockets</td>
                      <td>~/Library/Caches/hoja/stacks, run</td>
                      <td>~/.cache/hoja/stacks, run</td>
                    </tr>
                  </tbody>
                </table>
              </div>
              <Code
                label="portable data dir"
                code={`
export HOJA_DATA_DIR=/Users/you/hoja-data   # absolute, no ~, mode 0700

/Users/you/hoja-data/annotations/   # layers and exports
/Users/you/hoja-data/state/         # reading position and view state
/Users/you/hoja-data/stacks/        # per-repo stacks and history
# sockets stay in the cache, because socket paths are length limited`}
              />
              <ul className="docs-list">
                <li>
                  <strong>Private by default.</strong> Annotation JSON, exports,
                  cache files, and handoff bundles are written{" "}
                  <code className="docs-inline-code">0600</code>. Run, stack,
                  and handoff directories are{" "}
                  <code className="docs-inline-code">0700</code>.
                </li>
                <li>
                  <strong>Multi-process safe.</strong> Annotation writes take an
                  exclusive <code className="docs-inline-code">flock</code> on{" "}
                  <code className="docs-inline-code">&lt;hash&gt;.lock</code>{" "}
                  and rename into place, so a reader, an agent, and a batch job
                  cannot interleave a partial write.
                </li>
                <li>
                  <strong>No secrets at rest.</strong> PDF passwords are used in
                  memory and never stored. Remote source titles and error
                  messages strip the query string, fragment, and user info, so
                  signed URL tokens do not land in stacks or logs.
                </li>
                <li>
                  <strong>Safe URI allowlist.</strong> PDF links open{" "}
                  <code className="docs-inline-code">http</code> and{" "}
                  <code className="docs-inline-code">https</code>,{" "}
                  <code className="docs-inline-code">mailto</code> is copied,
                  and <code className="docs-inline-code">file</code>,{" "}
                  <code className="docs-inline-code">javascript</code>,{" "}
                  <code className="docs-inline-code">data</code>, and PDF{" "}
                  <code className="docs-inline-code">Launch</code> actions are
                  blocked before anything executes.
                </li>
                <li>
                  <strong>Portable data dir.</strong>{" "}
                  <code className="docs-inline-code">HOJA_DATA_DIR</code> takes
                  an absolute path only, rejects{" "}
                  <code className="docs-inline-code">~</code> and{" "}
                  <code className="docs-inline-code">..</code>, creates the tree
                  with mode <code className="docs-inline-code">0700</code>, and
                  refuses a directory you do not own or one that is group or
                  world writable.
                </li>
                <li>
                  <strong>Read-only toward your files.</strong> hoja never
                  rewrites the PDFs you open. Highlights, notes, and exports are
                  separate files in the annotation directory.
                </li>
              </ul>
              <Callout tone="tip" tag="Offline">
                Local reading never touches the network. Only a remote URL, an
                arXiv ID, or{" "}
                <code className="docs-inline-code">hoja setup</code> makes a
                request.
              </Callout>
            </Section>
          </article>
        </div>

        <SiteFooter markdownPath="/docs.md" />
      </div>
    </main>
  );
}
