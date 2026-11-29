import { SiteHeader } from "@/components/SiteHeader";
import { ENTITY_IDS, SITE_URL } from "@/lib/site-copy";
import type { Metadata } from "next";
import Link from "next/link";

const FAQS = [
  {
    q: "What is hoja?",
    a: "hoja is an open-source Rust terminal reader for any PDF (books, docs, slides, or arXiv papers), web articles, EPUB books, Markdown with LaTeX math, Typst files, and TeX files. It renders pixel-exact pages over the Kitty Graphics Protocol with continuous vertical scrolling inside Ghostty and Rex.",
  },
  {
    q: "Can hoja open any PDF?",
    a: "Yes. hoja opens any local PDF, remote http(s) PDF URLs validated by their %PDF- header and capped at 512 MiB per download, and password-protected PDFs via --password or HOJA_PDF_PASSWORD. Mixed page sizes and full-bleed covers keep their exact geometry, and dark slide decks are left untouched by OKLab recoloring. arXiv IDs, .md files with LaTeX, and .tex files open through the same viewer.",
  },
  {
    q: "Does hoja support highlights, notes, and continuous scrolling?",
    a: "Yes. hoja scrolls continuously by default with visible page dividers, and c toggles single-page mode. Tab cycles the SNIP, HL, and NOTE tool modes, s, h, and a select them directly, and 1 to 4 pick highlight colors. Highlights and notes persist as local JSON, one file per document and per layer. t or A opens the annotations drawer, where y exports Markdown to a file beside the layer JSON: exports up to 32 KiB are copied to the clipboard directly, and larger exports copy the exported file path. Esc clears a search or closes a modal and never quits; q and Ctrl+C quit.",
  },
  {
    q: "What can hoja open besides PDFs?",
    a: "Web articles (hoja https://example.com/post), EPUB books (hoja book.epub), Typst files (hoja notes.typ --watch), Markdown with LaTeX math, TeX files, arXiv IDs, and remote PDF URLs all open in the same reader. Articles convert from HTML to Markdown with defuddle when it is installed, or with a built-in pure-Rust extractor, and compile through sandboxed Typst with --root and raw-typst disabled. EPUB books are unpacked in memory with zip-bomb, zip-slip, XML entity, and DRM guards before they render. Both need typst on PATH.",
  },
  {
    q: "How do link hints and citation browsing work?",
    a: "Press the semicolon in reading mode and hoja labels every visible link, plus plain-text arXiv:YYMM.NNNNN mentions, with a color-coded chip: sky for internal jumps, mint for arXiv papers, PDFs, and web articles, amber for external web pages. Lowercase a-z or a click opens the target in place. Uppercase A-Z, Shift+Click, or Alt+Click fetches it in a background worker without stealing focus, and the chip flips to a 1/2* unseen counter when it lands. Backspace walks history back, inside a paper and across papers in the stack.",
  },
  {
    q: "Can I search across every open paper at once?",
    a: "Yes. Press F inside the reader to search every document in the stack, then Enter to jump into a hit in another document; Backspace returns you to where you started. Agents get the same index with hoja ctl search <query> [--limit N] [--json], which returns hits with document title, page, and snippet, plus truncated and searched_docs when the stack was too large for one control frame.",
  },
  {
    q: "How do agent annotations coexist with my own highlights?",
    a: "Each document has one human layer, written only by the reader, plus one JSON sidecar per agent layer: <hash>.json for your marks and <hash>.<agent>.json for each agent. An agent adds marks with hoja annot add --by <agent>, reads yours with hoja annot ls --by human, and clears only its own work with hoja annot clear --by <agent>. Human marks render solid while agent marks render with dashed underlines and hollow badges, so the two never look the same. v toggles agent layer visibility, T shows annotations across the whole stack, and in the drawer a filters by author while k promotes an agent mark into your notes. Phrase matching is reviewed by exit code: 3 means no match, 4 means the phrase repeats and the agent retries with --occurrence.",
  },
  {
    q: "Can I export my annotations as an Obsidian literature note?",
    a: "Yes. hoja annot export <target|--active> --obsidian -o note.md writes one Markdown note with YAML frontmatter for the title, document key, and export date, quotes and notes grouped by page, and Obsidian-safe escaping. Add --include-agent to append agent layers under their own heading. Files are written atomically with mode 0600, and an existing note is never replaced without --force.",
  },
  {
    q: "Does hoja work inside tmux?",
    a: "Yes. When TMUX is set, hoja wraps every graphics frame in the tmux passthrough sequence automatically, and hoja doctor reports the tmux state plus the allow-passthrough setting with the fix. If frames come out blank, run: tmux set -g allow-passthrough on.",
  },
  {
    q: "Can I keep hoja's data in my dotfiles, iCloud, or a git repo?",
    a: "Set HOJA_DATA_DIR to an absolute private directory (mode 0700, no tilde, no ..) and annotations/, state/, and stacks/ live there together. hoja rejects relative paths, refuses a directory you do not own or that is group or world writable, and keeps control sockets in the local cache because socket paths are length limited.",
  },
  {
    q: "Can hoja keep several papers open and be driven from another pane?",
    a: 'Yes. Every repo gets a document stack: b opens the switcher, the apostrophe key jumps to the last document, [ and ] walk the stack, x closes the current document, B toggles the wide rail at 140 columns, S toggles a side-by-side 2up spread on terminals at 160 columns or wider, F searches every open document, and T reads annotations across the whole stack. Any pane can drive the running reader with hoja ctl, for example hoja ctl open ./related-paper.pdf to push a paper in the background, hoja ctl switch 2, hoja ctl goto --page 7, hoja ctl search "scaled dot-product" to search the whole stack, or hoja ctl peek --text to read the visible page without moving it. Rex splits export HOJA_ANCHOR so the reader and the agent pane find each other.',
  },
  {
    q: "How does an AI agent learn to use hoja?",
    a: "hoja embeds its own agent playbooks in the binary, so they always match the installed version. hoja skills get core covers headless text and PNG extraction, annotation workflows, and troubleshooting, hoja skills get core --full adds every flag and JSON schema, hoja skills get annotate is the color coded study guide playbook, and hoja skills get rex covers driving a live reader beside an agent in Rex. hoja skills list shows everything available on the installed build.",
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
    q: "Can hoja live-preview Markdown, LaTeX, and Typst files?",
    a: "Yes. hoja notes.md --watch compiles Markdown with $...$ and $$...$$ through typst (cmarker and mitex) in roughly 100 ms warm, hoja paper.tex --watch compiles LaTeX via tectonic, and hoja notes.typ --watch compiles a Typst file with typst compile --root. All three keep your scroll position across reloads.",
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
    "hoja reads any PDF, arXiv preprint, slide deck, web article, or EPUB book in your terminal with continuous scroll, link hints that open citations in place, OKLab theme recoloring, and local highlights and notes.",
  alternates: {
    canonical: "/about",
  },
};

export default function AboutPage() {
  return (
    <main className="docs-main">
      <script
        type="application/ld+json"
        // biome-ignore lint/security/noDangerouslySetInnerHtml: static verified JSON-LD schema
        dangerouslySetInnerHTML={{ __html: JSON.stringify(ABOUT_GRAPH) }}
      />

      <SiteHeader />

      <div className="docs-shell">
        <header className="about-hero">
          <p className="eyebrow">Open Source · Rust · MIT</p>
          <h1 className="chapter-title docs-title">
            Pixel-exact PDFs <em>beside your coding agent.</em>
          </h1>
          <p className="docs-lead docs-hero-lead">
            hoja renders any local or remote PDF, slide deck, arXiv preprint,
            web article, EPUB book, Markdown with LaTeX math, Typst file, or TeX
            file straight into Ghostty and Rex over the Kitty Graphics Protocol.
            Built in Rust by <a href="https://www.railly.dev">Railly Hugo</a> at{" "}
            <a href="https://crafter.run">Crafter Station</a>.
          </p>
          <div className="docs-badge-row">
            <span className="docs-badge">MIT</span>
            <span className="docs-badge">macOS + Linux</span>
            <span className="docs-badge">Ghostty + Rex</span>
            <span className="docs-badge docs-badge-accent">v0.2.1</span>
          </div>
        </header>

        <section className="docs-grid-2" aria-label="When to use hoja">
          <div className="docs-card">
            <p className="docs-card-label">
              <span>When to use hoja</span>
              <span>fit</span>
            </p>
            <p className="docs-p">
              Reading PDFs, technical docs, slide decks, web articles, EPUB
              books, or ML and math papers in a Ghostty or Rex split pane with
              continuous scroll, link hints that open cited papers in your
              stack, highlights and notes, exact equation handoff, and live
              Markdown, LaTeX, or Typst watch.
            </p>
          </div>
          <div className="docs-card">
            <p className="docs-card-label">
              <span>When not to use hoja</span>
              <span>scope</span>
            </p>
            <p className="docs-p">
              Terminals without Kitty Graphics Protocol support (such as macOS
              Terminal.app), or workflows that need interactive PDF form
              filling, digital signatures, or editing PDF annotations in place
              (hoja stores highlights and notes locally and exports Markdown).
            </p>
          </div>
        </section>

        <section className="docs-section" id="faq" aria-labelledby="faq-title">
          <p className="docs-kicker">FAQ</p>
          <h2 className="docs-h2" id="faq-title">
            Frequently asked <em>questions.</em>
          </h2>
          <dl className="about-faq">
            {FAQS.map((item) => (
              <div className="about-faq-item" key={item.q}>
                <dt className="about-faq-q">{item.q}</dt>
                <dd className="about-faq-a">{item.a}</dd>
              </div>
            ))}
          </dl>
        </section>

        <footer className="docs-footer">
          <div className="docs-footer-links">
            <Link href="/">Interactive demo</Link>
            <Link href="/docs">Docs</Link>
            <a
              href="https://github.com/crafter-station/hoja"
              target="_blank"
              rel="noreferrer"
            >
              GitHub
            </a>
            <a href="/llms.txt">llms.txt</a>
            <a href="/llms-full.txt">llms-full.txt</a>
          </div>
          <span>hoja v0.2.1 · MIT · Built at Crafter Station</span>
        </footer>
      </div>
    </main>
  );
}
