import { MacWaitlistForm } from "@/components/MacWaitlistForm";
import { SiteFooter } from "@/components/SiteFooter";
import { SiteHeader } from "@/components/SiteHeader";
import { buildPageMetadata } from "@/lib/seo";
import { ENTITY_IDS, SITE_URL } from "@/lib/site-copy";
import Link from "next/link";

const MAC_TITLE = "Hoja for macOS — 120 FPS Spatial Study Desk";
const MAC_DESCRIPTION =
  "Join the waitlist for Hoja.app on macOS: 120 FPS Metal + Slug GPU Bezier curves, Contact Sheet chapter navigation, live hover loupes, and instant OKLab dark mode.";

export const metadata = buildPageMetadata({
  title: "Hoja for macOS",
  description: MAC_DESCRIPTION,
  path: "/mac",
  type: "website",
});

const MAC_GRAPH = {
  "@context": "https://schema.org",
  "@graph": [
    {
      "@type": "SoftwareApplication",
      "@id": `${SITE_URL}/mac#app`,
      name: "Hoja for macOS",
      url: `${SITE_URL}/mac`,
      description: MAC_DESCRIPTION,
      applicationCategory: "ProductivityApplication",
      operatingSystem: "macOS 14+ (Apple Silicon)",
      author: { "@id": ENTITY_IDS.person },
      publisher: { "@id": ENTITY_IDS.organization },
    },
    {
      "@type": "BreadcrumbList",
      "@id": `${SITE_URL}/mac#breadcrumb`,
      itemListElement: [
        { "@type": "ListItem", position: 1, name: "hoja", item: SITE_URL },
        {
          "@type": "ListItem",
          position: 2,
          name: "macOS",
          item: `${SITE_URL}/mac`,
        },
      ],
    },
  ],
};

const PROOF_METRICS = [
  {
    value: "120 FPS",
    label: "ProMotion Metal + Slug",
    detail:
      "Evaluates quadratic Bezier glyph outlines directly in Metal fragment shaders. Crisp at 1,750% zoom with zero bitmap atlas blur.",
  },
  {
    value: "13 ms",
    label: "Zero-copy mmap open",
    detail:
      "510-page textbooks map in ~13 ms; the full 7,692-page Stacks Project (15.7M glyphs) maps and validates in 69 ms.",
  },
  {
    value: "0 ms",
    label: "OKLab dark transfer",
    detail:
      "Instant Warm Paper to Silver Point OKLab dark flip on GPU. Preserves diagram hues and figure clarity without RGB inversion.",
  },
  {
    value: "1.x",
    label: "One-time offline license",
    detail:
      "Pay once for all 1.x releases, verified offline with Ed25519. No subscription, no account wall. The Rust CLI stays MIT forever.",
  },
] as const;

const SHOWCASE_SHOTS = [
  {
    src: "/mac/loupe-light.png",
    alt: "Hoja.app Chapter 4 Contact Sheet in Warm Paper with live GPU hover loupe previewing a Knowledge Graph diagram",
    tag: "Contact Sheet + GPU Loupe",
    caption:
      "Hover any chapter tick to inspect the live Metal-rendered page and highlight it on the desk before diving in.",
  },
  {
    src: "/mac/loupe-dark.png",
    alt: "Hoja.app Chapter 4 Contact Sheet in Silver Point OKLab Dark mode with dark GPU hover loupe",
    tag: "Silver Point OKLab Dark",
    caption:
      "Press T for an instant 0 ms perceptual dark switch across every page, figure, and preview thumbnail.",
  },
  {
    src: "/mac/chapters-popover.png",
    alt: "Hoja.app top floating breadcrumb pill expanded into a visual chapter contact-sheet switcher with live Metal thumbnails",
    tag: "Visual Chapter Switcher",
    caption:
      "See the spatial shape and figure count of every chapter at a glance, then fly straight to its contact sheet.",
  },
  {
    src: "/mac/spotlight-preview.png",
    alt: "Hoja.app Spotlight search showing 80 sub-millisecond matches with a live right-hand GPU preview pane",
    tag: "Sub-ms Spotlight Preview",
    caption:
      "Search full-book text in under a millisecond with live right-hand GPU previews and orange match ticks on the filmstrip.",
  },
] as const;

export default function MacWaitlistPage() {
  return (
    <main className="docs-main mac-page">
      <script
        type="application/ld+json"
        // biome-ignore lint/security/noDangerouslySetInnerHtml: static verified JSON-LD schema
        dangerouslySetInnerHTML={{ __html: JSON.stringify(MAC_GRAPH) }}
      />

      <SiteHeader />

      <div className="mac-shell">
        <header className="mac-hero">
          <p className="eyebrow">
            HOJA FOR MACOS · APPLE SILICON · 120 HZ PROMOTION
          </p>
          <h1 className="chapter-title mac-title">
            Your whole book. <em>One spatial desk.</em>
          </h1>
          <p className="docs-lead mac-lead">
            A native macOS Metal reader with Slug GPU Bezier curves, Contact
            Sheet chapter navigation, live hover loupes, and zero-latency OKLab
            dark mode. Pages stay immutable and spatially fixed so you never
            lose your place.
          </p>

          <MacWaitlistForm source="mac-hero" />

          <div className="mac-hero-frame">
            <video
              src="/mac/hoja-launch.mp4"
              poster="/mac/loupe-light.png"
              controls
              playsInline
              preload="metadata"
              aria-label={MAC_TITLE}
              className="mac-hero-img"
            >
              <track kind="captions" />
            </video>
          </div>
        </header>

        <section className="mac-section" aria-labelledby="mac-proof-heading">
          <p className="docs-kicker">VERIFIED ON APPLE SILICON</p>
          <h2 className="docs-h2" id="mac-proof-heading">
            Built like an <em>instrument</em>, not an Electron wrapper.
          </h2>
          <div className="mac-metrics-grid">
            {PROOF_METRICS.map((item) => (
              <div className="docs-card mac-metric-card" key={item.label}>
                <p className="mac-metric-value">{item.value}</p>
                <p className="mac-metric-label">{item.label}</p>
                <p className="docs-p">{item.detail}</p>
              </div>
            ))}
          </div>
        </section>

        <section className="mac-section" aria-labelledby="mac-shots-heading">
          <p className="docs-kicker">CONTACT SHEET NAVIGATION</p>
          <h2 className="docs-h2" id="mac-shots-heading">
            Scan, preview, <em>dive in</em>.
          </h2>
          <p className="docs-lead">
            Three spatial zoom levels: Whole Book map, Chapter Contact Sheet,
            and focused reading with periphery dimming.
          </p>

          <div className="mac-gallery">
            {SHOWCASE_SHOTS.map((shot) => (
              <figure className="mac-shot-card" key={shot.src}>
                <div className="mac-shot-img-wrap">
                  <img
                    src={shot.src}
                    alt={shot.alt}
                    width={1600}
                    height={1000}
                    loading="lazy"
                    className="mac-shot-img"
                  />
                </div>
                <figcaption className="mac-shot-caption">
                  <span className="mac-shot-tag">{shot.tag}</span>
                  <span>{shot.caption}</span>
                </figcaption>
              </figure>
            ))}
          </div>
        </section>

        <section
          className="mac-section mac-bottom-cta"
          aria-labelledby="mac-join-heading"
        >
          <p className="docs-kicker">EARLY ACCESS · LAUNCH DISCOUNT</p>
          <h2 className="docs-h2" id="mac-join-heading">
            Get notified when the <em>notarized DMG</em> ships.
          </h2>
          <p className="docs-lead">
            Waitlist members get early launch pricing on the one-time 1.x
            license (with a free local trial on your own PDFs). Want the
            terminal reader today?{" "}
            <Link href="/docs" className="mac-inline-link">
              Install the free MIT CLI
            </Link>
            .
          </p>
          <MacWaitlistForm source="mac-footer" />
        </section>

        <SiteFooter showBrand />
      </div>
    </main>
  );
}
