import { ENTITY_IDS, SITE_URL } from "@/lib/site-copy";
import type { Metadata } from "next";
import Link from "next/link";

const FAQS = [
  {
    q: "What is hoja?",
    a: "hoja is an open-source Rust terminal reader for any PDF (books, docs, slides, or arXiv papers), Markdown with LaTeX math, and TeX files. It renders pixel-exact pages over the Kitty Graphics Protocol with continuous vertical scrolling inside Ghostty and Rex.",
  },
  {
    q: "Can hoja open any PDF?",
    a: "Yes. hoja opens any local PDF, remote http(s) PDF URLs validated by their %PDF- header and capped at 512 MiB per download, and password-protected PDFs via --password or HOJA_PDF_PASSWORD. Mixed page sizes and full-bleed covers keep their exact geometry, and dark slide decks are left untouched by OKLab recoloring. arXiv IDs, .md files with LaTeX, and .tex files open through the same viewer.",
  },
  {
    q: "Does hoja support highlights, notes, and continuous scrolling?",
    a: "Yes. hoja scrolls continuously by default with visible page dividers, and c toggles single-page mode. Tab cycles the SNIP, HL, and NOTE tool modes, s, h, and a select them directly, and 1 to 4 pick highlight colors. Highlights and notes persist as local JSON. t or A opens the annotations drawer, where y exports Markdown to a file beside the JSON: exports up to 32 KiB are copied to the clipboard directly, and larger exports copy the exported file path.",
  },
  {
    q: "How does OKLab recoloring differ from dark-mode PDF inversion?",
    a: "Naive RGB inversion flips red plots to cyan and corrupts photographs. hoja reads terminal background and foreground colors via OSC 10/11 and maps neutral paper and ink through a 64^3 OKLab lightness transfer LUT while preserving vector chroma and masking embedded raster photos occupying under 75% of page area. Dark, chromatic, or busy pages are detected and kept uncropped and unrecolored, so full-bleed covers and colored slides keep their original layout and color.",
  },
  {
    q: "Which terminals support hoja?",
    a: "Any terminal implementing the Kitty Graphics Protocol and OSC 10/11 theme queries on macOS or Linux. hoja is built and tested primarily for Ghostty and Rex (including a native Rex Cmd+Shift+P Lua plugin via hoja rex install).",
  },
  {
    q: "How does equation handoff to coding agents work?",
    a: "Dragging a selection box over any equation (or pressing y / @ to hand off the visible portion of the center page) renders that exact region at 2x density in crisp paper ink with the full-page width capped at 3600 px, saves region.png, selection.md, and meta.json under ~/.cache/hoja/handoff/, and copies the path via OSC 52 and pbcopy so you can paste it into fx, Codex, or Claude Code.",
  },
  {
    q: "Can hoja live-preview Markdown and LaTeX files?",
    a: "Yes. hoja notes.md --watch compiles Markdown with $...$ and $$...$$ through typst (cmarker and mitex) in roughly 100 ms warm, and hoja paper.tex --watch compiles LaTeX via tectonic without losing your scroll position.",
  },
  {
    q: "How do I install hoja?",
    a: "Install via shell script (curl -fsSL https://hoja.crafter.run/install.sh | sh), Homebrew (brew install crafter-station/tap/hoja), Bun or npm (bun add -g @crafter/hoja or npm install -g @crafter/hoja), or Cargo (cargo install hoja). Then run hoja setup once to download and SHA-256 verify libpdfium.",
  },
  {
    q: "What license is hoja released under and who maintains it?",
    a: "hoja is MIT-licensed and uses pdfium-render (Apache/BSD) instead of AGPL MuPDF. It is authored by Railly Hugo and published by Crafter Station.",
  },
];

const ABOUT_GRAPH = {
  "@context": "https://schema.org",
  "@graph": [
    {
      "@type": "Organization",
      "@id": ENTITY_IDS.organization,
      name: "Crafter Station",
      url: "https://crafter.run",
    },
    {
      "@type": "Person",
      "@id": ENTITY_IDS.person,
      name: "Railly Hugo",
      url: "https://www.railly.dev",
    },
    {
      "@type": "AboutPage",
      "@id": ENTITY_IDS.aboutPage,
      name: "About hoja and FAQ",
      url: `${SITE_URL}/about`,
      breadcrumb: { "@id": ENTITY_IDS.aboutBreadcrumb },
      mainEntity: { "@id": ENTITY_IDS.app },
      publisher: { "@id": ENTITY_IDS.organization },
    },
    {
      "@type": "BreadcrumbList",
      "@id": ENTITY_IDS.aboutBreadcrumb,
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
          name: "About & FAQ",
          item: `${SITE_URL}/about`,
        },
      ],
    },
    {
      "@type": "FAQPage",
      "@id": ENTITY_IDS.aboutFaq,
      mainEntity: FAQS.map((item) => ({
        "@type": "Question",
        name: item.q,
        acceptedAnswer: {
          "@type": "Answer",
          text: item.a,
        },
      })),
    },
  ],
};

export const metadata: Metadata = {
  title: "About & FAQ | hoja",
  description:
    "hoja reads any PDF, arXiv preprint, or slide deck with continuous scroll, OKLab theme recoloring, local highlights and notes, and agent handoff.",
  alternates: {
    canonical: "/about",
  },
};

export default function AboutPage() {
  return (
    <main
      style={{
        minHeight: "100svh",
        background: "var(--bg)",
        color: "var(--fg)",
        padding: "clamp(2rem, 5vw, 4.5rem) var(--gutter-x)",
      }}
    >
      <script
        type="application/ld+json"
        // biome-ignore lint/security/noDangerouslySetInnerHtml: static verified JSON-LD schema
        dangerouslySetInnerHTML={{ __html: JSON.stringify(ABOUT_GRAPH) }}
      />

      <div style={{ maxWidth: "52rem", margin: "0 auto" }}>
        <nav
          aria-label="Breadcrumb"
          style={{
            display: "flex",
            alignItems: "center",
            gap: "0.6rem",
            fontFamily: "var(--font-mono)",
            fontSize: "var(--text-micro)",
            letterSpacing: "var(--tracking-micro)",
            textTransform: "uppercase",
            color: "var(--terminal-subtle)",
            marginBottom: "2rem",
          }}
        >
          <Link href="/" style={{ color: "var(--fg)", textDecoration: "none" }}>
            hoja
          </Link>
          <span aria-hidden="true">/</span>
          <span>About &amp; FAQ</span>
        </nav>

        <p className="eyebrow">Open Source · Rust · MIT</p>
        <h1
          className="chapter-title"
          style={{
            fontSize: "clamp(2.4rem, 4.6vw, 3.8rem)",
            marginTop: "0.5rem",
            marginBottom: "1.25rem",
          }}
        >
          Pixel-exact PDFs <em>beside your coding agent.</em>
        </h1>
        <p
          className="lead-copy"
          style={{ maxWidth: "64ch", marginBottom: "2.5rem" }}
        >
          hoja renders any local or remote PDF, slide deck, arXiv preprint,
          Markdown with LaTeX math, or TeX file straight into Ghostty and Rex
          over the Kitty Graphics Protocol. Built in Rust by{" "}
          <a
            href="https://www.railly.dev"
            style={{ color: "var(--fg)", textDecoration: "underline" }}
          >
            Railly Hugo
          </a>{" "}
          at{" "}
          <a
            href="https://crafter.run"
            style={{ color: "var(--fg)", textDecoration: "underline" }}
          >
            Crafter Station
          </a>
          .
        </p>

        <section
          aria-label="When to use hoja"
          style={{
            display: "grid",
            gridTemplateColumns: "repeat(auto-fit, minmax(260px, 1fr))",
            gap: "1rem",
            marginBottom: "3rem",
          }}
        >
          <div className="code-card" style={{ padding: "1.1rem 1.25rem" }}>
            <div className="code-card-label">
              <span>When to use hoja</span>
              <span>fit</span>
            </div>
            <p style={{ color: "var(--terminal-muted)", margin: 0 }}>
              Reading PDFs, technical docs, slide decks, or ML and math papers
              in a Ghostty or Rex split pane with continuous scroll, highlights
              and notes, exact equation handoff, and live Markdown or LaTeX
              watch.
            </p>
          </div>
          <div className="code-card" style={{ padding: "1.1rem 1.25rem" }}>
            <div className="code-card-label">
              <span>When not to use hoja</span>
              <span>scope</span>
            </div>
            <p style={{ color: "var(--terminal-muted)", margin: 0 }}>
              Terminals without Kitty Graphics Protocol support (such as macOS
              Terminal.app), or workflows that need interactive PDF form
              filling, digital signatures, or editing PDF annotations in place
              (hoja stores highlights and notes locally and exports Markdown).
            </p>
          </div>
        </section>

        <section aria-label="Frequently asked questions">
          <h2
            className="chapter-title"
            style={{
              fontSize: "clamp(1.75rem, 3vw, 2.3rem)",
              marginBottom: "1.5rem",
            }}
          >
            Frequently asked <em>questions.</em>
          </h2>
          <dl style={{ display: "grid", gap: "1.1rem", margin: 0 }}>
            {FAQS.map((item) => (
              <div
                key={item.q}
                style={{
                  padding: "1.1rem 1.25rem",
                  borderRadius: "8px",
                  border: "1px solid var(--rule-subtle)",
                  background: "rgba(24, 24, 27, 0.72)",
                }}
              >
                <dt
                  style={{
                    fontFamily: "var(--font-sans)",
                    fontWeight: 500,
                    fontSize: "1rem",
                    color: "var(--fg)",
                    marginBottom: "0.45rem",
                  }}
                >
                  {item.q}
                </dt>
                <dd
                  style={{
                    margin: 0,
                    fontSize: "0.9rem",
                    lineHeight: 1.58,
                    color: "var(--terminal-muted)",
                  }}
                >
                  {item.a}
                </dd>
              </div>
            ))}
          </dl>
        </section>

        <footer
          style={{
            marginTop: "3rem",
            paddingTop: "1.5rem",
            borderTop: "1px solid var(--rule-subtle)",
            display: "flex",
            flexWrap: "wrap",
            gap: "1.4rem",
            fontFamily: "var(--font-mono)",
            fontSize: "var(--text-micro)",
            letterSpacing: "var(--tracking-micro)",
            textTransform: "uppercase",
            color: "var(--terminal-subtle)",
          }}
        >
          <Link href="/" style={{ color: "var(--fg)", textDecoration: "none" }}>
            Interactive Demo
          </Link>
          <a
            href="https://github.com/crafter-station/hoja"
            target="_blank"
            rel="noreferrer"
            style={{ color: "var(--fg)", textDecoration: "none" }}
          >
            GitHub
          </a>
          <a
            href="/llms.txt"
            style={{ color: "var(--fg)", textDecoration: "none" }}
          >
            llms.txt
          </a>
          <a
            href="/llms-full.txt"
            style={{ color: "var(--fg)", textDecoration: "none" }}
          >
            llms-full.txt
          </a>
        </footer>
      </div>
    </main>
  );
}
