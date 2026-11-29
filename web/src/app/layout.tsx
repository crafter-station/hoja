import {
  DESCRIPTION,
  ENTITY_IDS,
  OG_ALT,
  SITE_URL,
  TITLE,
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
    },
    {
      "@type": "Person",
      "@id": ENTITY_IDS.person,
      name: "Railly Hugo",
      url: "https://www.railly.dev",
    },
    {
      "@type": "WebSite",
      "@id": ENTITY_IDS.website,
      name: "hoja",
      alternateName: "hoja.crafter.run",
      url: SITE_URL,
      hasPart: [
        { "@id": `${SITE_URL}/docs#page` },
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
      disambiguatingDescription:
        "Open-source Rust terminal PDF, paper, slide deck, and live Markdown/LaTeX reader for Ghostty and Rex using the Kitty Graphics Protocol, continuous scroll, OKLab theme recoloring, and local highlights and notes.",
      url: SITE_URL,
      applicationCategory: "DeveloperApplication",
      operatingSystem: "macOS, Linux",
      softwareVersion: "0.2.1",
      isAccessibleForFree: true,
      license: "https://opensource.org/licenses/MIT",
      codeRepository: "https://github.com/crafter-station/hoja",
      keywords: [
        "terminal PDF reader",
        "arXiv reader in terminal",
        "LaTeX terminal viewer",
        "Ghostty PDF",
        "Rex terminal PDF",
        "OKLab theme recoloring",
        "Kitty Graphics Protocol",
        "PDF highlights and notes",
        "live LaTeX preview",
      ],
      featureList: [
        "Open any local or remote PDF by path, URL, or arXiv ID",
        "Password-protected PDFs via --password or HOJA_PDF_PASSWORD",
        "Continuous vertical scroll with visible page dividers",
        "OKLab theme recoloring with dark-slide detection",
        "Per-page auto-crop for narrow split panes",
        "2x equation handoff to coding agents over OSC 52",
        "Local highlights and notes with Markdown export",
        "Live Typst and tectonic watch for Markdown and LaTeX",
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
      codeRepository: "https://github.com/crafter-station/hoja",
      programmingLanguage: "Rust",
      license: "https://opensource.org/licenses/MIT",
      author: { "@id": ENTITY_IDS.person },
      publisher: { "@id": ENTITY_IDS.organization },
    },
  ],
};

export const metadata: Metadata = {
  metadataBase: new URL(SITE_URL),
  title: TITLE,
  description: DESCRIPTION,
  alternates: {
    canonical: "/",
  },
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
