import { ALL_ROUTES, routeUrl } from "@/lib/routes";
import {
  BREW_TAP_URL,
  CANONICAL_ONE_LINER,
  CRATES_URL,
  DESCRIPTION,
  ENTITY_IDS,
  GITHUB_URL,
  LAST_MODIFIED,
  NPM_URL,
  OG_ALT,
  SITE_URL,
  TITLE,
  VERSION,
} from "@/lib/site-copy";
import type { Metadata } from "next";
import { Geist, Geist_Mono, Instrument_Serif } from "next/font/google";
import "./globals.css";

const instrumentSerif = Instrument_Serif({
  subsets: ["latin"],
  weight: "400",
  style: ["normal", "italic"],
  variable: "--font-display",
  display: "swap",
});

const geist = Geist({
  subsets: ["latin"],
  variable: "--font-sans",
  display: "swap",
});

const geistMono = Geist_Mono({
  subsets: ["latin"],
  variable: "--font-mono",
  display: "swap",
});

const ENTITY_GRAPH = {
  "@context": "https://schema.org",
  "@graph": [
    {
      "@type": "Organization",
      "@id": ENTITY_IDS.organization,
      name: "Crafter Station",
      url: "https://crafter.run",
      logo: `${SITE_URL}/logo-dark.svg`,
      sameAs: ["https://github.com/crafter-station", "https://crafter.run"],
    },
    {
      "@type": "Person",
      "@id": ENTITY_IDS.person,
      name: "Railly Hugo",
      url: "https://www.railly.dev",
      sameAs: ["https://github.com/Railly", "https://www.railly.dev"],
    },
    {
      "@type": "WebSite",
      "@id": ENTITY_IDS.website,
      name: "hoja",
      alternateName: "hoja.crafter.run",
      url: SITE_URL,
      hasPart: [
        ...ALL_ROUTES.filter((r) => r.path !== "/" && r.path !== "/about").map(
          (r) => ({ "@id": `${routeUrl(r.path)}#page` }),
        ),
        {
          "@id": ENTITY_IDS.aboutPage,
          breadcrumb: { "@id": ENTITY_IDS.aboutBreadcrumb },
        },
        { "@id": ENTITY_IDS.aboutFaq },
      ],
      publisher: { "@id": ENTITY_IDS.organization },
    },
    {
      "@type": "SoftwareApplication",
      "@id": ENTITY_IDS.app,
      name: "hoja",
      alternateName: "hoja.crafter.run",
      description: CANONICAL_ONE_LINER,
      disambiguatingDescription: CANONICAL_ONE_LINER,
      url: SITE_URL,
      downloadUrl: `${SITE_URL}/install.sh`,
      installUrl: `${SITE_URL}/docs`,
      screenshot: `${SITE_URL}/og.png`,
      applicationCategory: "DeveloperApplication",
      operatingSystem: "macOS, Linux",
      softwareRequirements:
        "Terminal with Kitty Graphics Protocol and OSC 10/11 theme queries (tested on Ghostty and Rex); optional typst and tectonic for Markdown, Typst, web articles, EPUB, and LaTeX.",
      softwareVersion: VERSION,
      dateModified: LAST_MODIFIED,
      isAccessibleForFree: true,
      license: "https://opensource.org/licenses/MIT",
      codeRepository: GITHUB_URL,
      sameAs: [GITHUB_URL, CRATES_URL, NPM_URL, BREW_TAP_URL],
      keywords: [
        "terminal PDF reader",
        "terminal reading desk",
        "arXiv reader in terminal",
        "Claude Code read PDF",
        "Codex read PDF",
        "Ghostty PDF viewer",
        "Rex terminal PDF",
        "EPUB reader terminal",
        "read web articles in terminal",
        "Typst live preview terminal",
        "LaTeX terminal viewer",
        "OKLab dark mode PDF without inverting colors",
        "Kitty Graphics Protocol",
        "tmux allow-passthrough",
        "Obsidian literature note from PDF",
        "bidirectional agent annotations",
        "cross-stack PDF search",
      ],
      featureList: [
        "Open local PDFs, remote PDF URLs, encrypted PDFs, arXiv IDs, web articles, EPUB books, Typst, LaTeX, and Markdown with math",
        "Pixel-exact rendering through pdfium-render over the Kitty Graphics Protocol at 100+ FPS",
        "64^3 OKLab perceptual theme recoloring that preserves plot hues, masks raster photos, and leaves dark slides untouched",
        "Link hints on ; to jump internal anchors and fetch cited arXiv papers or articles in the background",
        "Lazy per-repo multi-document stack (20+ PDFs boot in ~450 ms) with F cross-stack search and 2up spread",
        "Live agent control plane (hoja ctl peek, open, goto, switch, search) without stealing focus",
        "Isolated human and agent annotation layers (hoja annot apply) with dashed agent underlines and k promotion",
        "Obsidian literature note export with YAML frontmatter (hoja annot export --obsidian)",
        "2x paper-ink equation handoff over OSC 52 and pbcopy for Claude Code, Codex, and fx",
        "Embedded agent playbooks (hoja skills get core/annotate/rex) and npx skills add crafter-station/hoja",
        "Automatic tmux Kitty graphics passthrough and portable HOJA_DATA_DIR",
      ],
      offers: {
        "@type": "Offer",
        price: "0",
        priceCurrency: "USD",
      },
      author: { "@id": ENTITY_IDS.person },
      publisher: { "@id": ENTITY_IDS.organization },
    },
    {
      "@type": "SoftwareSourceCode",
      "@id": ENTITY_IDS.source,
      name: "hoja",
      codeRepository: GITHUB_URL,
      programmingLanguage: "Rust",
      license: "https://opensource.org/licenses/MIT",
      author: { "@id": ENTITY_IDS.person },
      publisher: { "@id": ENTITY_IDS.organization },
    },
  ],
};

export const metadata: Metadata = {
  metadataBase: new URL(SITE_URL),
  title: {
    default: TITLE,
    template: "%s | hoja",
  },
  description: DESCRIPTION,
  openGraph: {
    title: TITLE,
    description: DESCRIPTION,
    url: SITE_URL,
    siteName: "hoja",
    type: "website",
    images: [
      {
        url: "/og.png",
        width: 1200,
        height: 630,
        alt: OG_ALT,
      },
    ],
  },
  twitter: {
    card: "summary_large_image",
    title: TITLE,
    description: DESCRIPTION,
    images: ["/og.png"],
  },
};

const THEME_BOOTSTRAP = `(function(){try{var p=localStorage.getItem("hoja-theme");if(p!=="dark"&&p!=="light"){p="system";}var r=p;if(p==="system"){r=window.matchMedia("(prefers-color-scheme: light)").matches?"light":"dark";}var e=document.documentElement;e.dataset.theme=r;e.dataset.themePref=p;e.style.colorScheme=r;}catch(err){}})();`;

export default function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode;
}>) {
  return (
    <html
      lang="en"
      suppressHydrationWarning
      className={`${instrumentSerif.variable} ${geist.variable} ${geistMono.variable}`}
    >
      <head>
        <script
          // biome-ignore lint/security/noDangerouslySetInnerHtml: first-paint theme bootstrap, no flash
          dangerouslySetInnerHTML={{ __html: THEME_BOOTSTRAP }}
        />
      </head>
      <body>
        <script
          type="application/ld+json"
          // biome-ignore lint/security/noDangerouslySetInnerHtml: static verified JSON-LD schema
          dangerouslySetInnerHTML={{ __html: JSON.stringify(ENTITY_GRAPH) }}
        />
        {children}
      </body>
    </html>
  );
}
