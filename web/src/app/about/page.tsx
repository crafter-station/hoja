import { SiteFooter } from "@/components/SiteFooter";
import { SiteHeader } from "@/components/SiteHeader";
import { buildPageMetadata } from "@/lib/seo";
import { ENTITY_IDS, SITE_URL, VERSION } from "@/lib/site-copy";
import Link from "next/link";

const FAQS = [
  {
    q: "What is hoja?",
    a: "hoja is an MIT-licensed Rust terminal reading desk for PDFs, arXiv papers, web articles, EPUB books, Typst files, LaTeX, and Markdown math, built so you and your coding agent read and annotate the same document side by side in Ghostty and Rex.",
  },
  {
    q: "Does hoja work with Claude Code, Codex, and fx?",
    a: "Yes. Run npx skills add crafter-station/hoja once and Claude Code, Codex, or fx gets the hoja skill backed by embedded binary playbooks (hoja skills get core, annotate, and rex) to peek at your open page, search every open paper, push citations without stealing focus, and write isolated annotations.",
  },
  {
    q: "How does hoja compare to tdf, fancy-cat, or zathura?",
    a: "hoja uses pdfium-render (Apache/BSD) instead of AGPL-3.0 MuPDF so the binary stays MIT-licensed, adds 64^3 OKLab color-preserving dark mode, multi-format inputs (web articles, EPUB, Typst, LaTeX, Markdown), ; link hints, cross-stack search, and a live coding-agent control plane. zathura still wins on Linux X11/Wayland without a Kitty-graphics terminal, and macOS Preview wins for PDF form filling and digital signatures.",
  },
  {
    q: "Which terminals are supported, and what about Kitty or WezTerm?",
    a: "hoja is built and tested on Ghostty and Rex on macOS and Linux (with automatic tmux passthrough wrapping). Other terminals implementing the Kitty Graphics Protocol and OSC 10/11 theme queries such as Kitty or WezTerm are not CI-tested yet; run hoja doctor inside your terminal pane to verify graphics and theme detection. macOS Terminal.app is not supported.",
  },
  {
    q: "Can hoja open any PDF?",
    a: "Yes. hoja opens local PDFs, remote http(s) PDF URLs validated by their %PDF- header and capped at 512 MiB, and password-protected PDFs via --password or HOJA_PDF_PASSWORD. Mixed page sizes keep their exact geometry, and dark slide decks are skipped by OKLab recoloring.",
  },
  {
    q: "Does hoja support highlights, notes, and continuous scrolling?",
    a: "Yes. hoja scrolls continuously by default with visible page dividers, and c toggles single-page mode. Tab cycles SNIP, HL, and NOTE modes, s, h, and a select them directly, and 1 to 4 pick highlight colors. Highlights and notes persist as local JSON, one file per document and per layer. t or A opens the annotations drawer, where y exports Markdown beside the layer JSON. Esc clears a search or closes a modal and never quits; q and Ctrl+C quit.",
  },
  {
    q: "What can hoja open besides PDFs?",
    a: "Web articles (hoja https://example.com/post), EPUB books (hoja book.epub), Typst files (hoja notes.typ --watch), Markdown with LaTeX math, TeX files, arXiv IDs, and remote PDF URLs all open in the same reader. Articles convert from HTML to Markdown with defuddle when installed (or a built-in pure-Rust extractor) and compile through sandboxed Typst with --root and raw-typst disabled. EPUB books unpack in memory with zip-bomb, zip-slip, XML entity, and DRM guards.",
  },
  {
    q: "How do link hints and citation browsing work?",
    a: "Press ; in reading mode and hoja labels every visible link, plus plain-text arXiv:YYMM.NNNNN mentions, with a color-coded chip: sky for internal jumps, mint for arXiv papers, PDFs, and web articles, amber for external web pages. Lowercase a-z opens in place; uppercase A-Z, Shift+Click, or Alt+Click fetches in a background worker without stealing focus, flipping to a 1/2* unseen counter when it lands. Backspace walks history back inside and across papers.",
  },
  {
    q: "Can I search across every open paper at once?",
    a: "Yes. Press F inside the reader to search every document in the stack, then Enter to jump into a hit in another document; Backspace returns you to where you started. Agents get the same index with hoja ctl search <query> [--limit N] [--json].",
  },
  {
    q: "How do agent annotations coexist with my own highlights?",
    a: "Each document has one human layer (<hash>.json, written only by the reader) plus one JSON sidecar per agent (<hash>.<agent>.json). An agent adds marks with hoja annot add or apply --by <agent>, reads yours with hoja annot ls --by human, and clears only its own layer. Human marks render solid while agent marks render with dashed underlines and hollow badges. v toggles agent visibility, T shows annotations across the stack, and k in the drawer promotes an agent mark into your notes.",
  },
  {
    q: "Can I export my annotations as an Obsidian literature note?",
    a: "Yes. hoja annot export <target|--active> --obsidian -o note.md writes one Markdown note with YAML frontmatter for title, document key, and export date, quotes and notes grouped by page, and Obsidian-safe escaping. Add --include-agent to append agent layers under their own heading. Writes are atomic with mode 0600 and never overwrite without --force.",
  },
  {
    q: "Does hoja work inside tmux?",
    a: "Yes. When TMUX is set, hoja wraps every graphics frame in the tmux passthrough sequence automatically, and hoja doctor checks allow-passthrough. If frames come out blank, run: tmux set -g allow-passthrough on.",
  },
  {
    q: "Can I keep hoja's data in my dotfiles, iCloud, or a git repo?",
    a: "Set HOJA_DATA_DIR to an absolute private directory (mode 0700, no tilde, no ..) and annotations/, state/, and stacks/ live there together. Control sockets remain in the local cache because Unix socket paths are length limited.",
  },
  {
    q: "Can hoja keep several papers open and be driven from another pane?",
    a: "Yes. Every repo gets a lazy document stack (20+ PDFs boot in ~450 ms): b opens the switcher, apostrophe jumps to the last doc, [ and ] walk the stack, x closes one, B toggles the wide rail at 140 columns, S toggles 2up spread at 160+ columns, F searches every open doc, and T reads annotations across the stack. Any pane can drive the reader with hoja ctl open, switch, goto, search, or peek. Rex splits export HOJA_ANCHOR so the reader and agent pane pair automatically.",
  },
  {
    q: "How does an AI agent learn to use hoja?",
    a: "Run npx skills add crafter-station/hoja, and the binary embeds its own version-matched playbooks: hoja skills get core (--full for every flag and schema), hoja skills get annotate, and hoja skills get rex.",
  },
  {
    q: "How does OKLab recoloring differ from dark-mode PDF inversion?",
    a: "Naive RGB inversion flips red plots to cyan and corrupts photographs. hoja reads terminal background and foreground colors via OSC 10/11 and maps neutral paper and ink through a 64^3 OKLab lightness LUT while preserving vector chroma and masking embedded raster photos under 75% of page area. Dark, chromatic, or busy pages are kept uncropped and unrecolored.",
  },
  {
    q: "How does equation handoff to coding agents work?",
    a: "Dragging a SNIP selection box over any equation (or pressing y / @ for the visible center page) renders that region at 2x density in crisp paper ink (capped at 3600 px full-page width), saves region.png, selection.md, and meta.json under ~/.cache/hoja/handoff/, and copies the path via OSC 52 and pbcopy.",
  },
  {
    q: "Can hoja live-preview Markdown, LaTeX, and Typst files?",
    a: "Yes. hoja notes.md --watch compiles Markdown math through typst (cmarker and mitex) in ~100 ms warm, hoja paper.tex --watch compiles LaTeX via tectonic, and hoja notes.typ --watch compiles Typst with --root, all while keeping your scroll position intact.",
  },
  {
    q: "How do I install hoja?",
    a: "Install via shell script (curl -fsSL https://hoja.crafter.run/install.sh | sh), Homebrew (brew install crafter-station/tap/hoja), Bun or npm (bun add -g @crafter/hoja), or Cargo (cargo install hoja). Then run hoja setup once and npx skills add crafter-station/hoja to teach your coding agent.",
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

const ABOUT_DESCRIPTION =
  "Architecture, terminal compatibility, Claude Code/Codex/fx integration, honest scope limits, and FAQ for hoja, the MIT-licensed Rust terminal reading desk.";

export const metadata = buildPageMetadata({
  title: "About & FAQ",
  description: ABOUT_DESCRIPTION,
  path: "/about",
  type: "website",
  ogImage: `/api/og?title=${encodeURIComponent("About hoja & FAQ")}&eyebrow=${encodeURIComponent(`OPEN SOURCE · RUST · MIT · v${VERSION}`)}`,
  ogAlt: "About hoja & FAQ",
});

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
          <p className="eyebrow">Open Source · Rust · MIT · v{VERSION}</p>
          <h1 className="chapter-title docs-title">
            The terminal reading desk <em>beside your coding agent.</em>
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
            <span className="docs-badge docs-badge-accent">v{VERSION}</span>
            <a href="/about.md" className="docs-badge">
              View .md
            </a>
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
              books, or ML and math papers beside Claude Code, Codex, or fx in
              Ghostty or Rex with continuous scroll, ; citation hints,
              cross-stack search, layered agent annotations, 2x equation
              handoff, Obsidian export, and live Markdown/LaTeX/Typst watch.
            </p>
          </div>
          <div className="docs-card">
            <p className="docs-card-label">
              <span>When not to use hoja</span>
              <span>scope</span>
            </p>
            <p className="docs-p">
              Terminals without Kitty Graphics Protocol support (such as macOS
              Terminal.app), DRM-locked EPUBs, or workflows needing interactive
              PDF form filling, digital signatures, or in-place PDF annotation
              editing. See our{" "}
              <Link href="/compare">honest comparison page</Link> for
              alternatives.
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

        <SiteFooter markdownPath="/about.md" />
      </div>
    </main>
  );
}
