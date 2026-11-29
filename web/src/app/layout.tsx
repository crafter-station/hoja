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

const SITE_URL = "https://hoja.crafter.run";
const TITLE = "hoja — Terminal Paper & LaTeX Reader for Ghostty and Rex";
const DESCRIPTION =
  "Pixel-exact arXiv PDFs and live LaTeX in Ghostty and Rex. OKLab ink transfer, odd/even auto-crop, and 2x equation handoff over OSC 52. Open source (MIT).";

const ENTITY_GRAPH = {
  "@context": "https://schema.org",
  "@graph": [
    {
      "@type": "Organization",
      "@id": "https://crafter.run/#organization",
      name: "Crafter Station",
      url: "https://crafter.run",
    },
    {
      "@type": "Person",
      "@id": "https://www.railly.dev/#person",
      name: "Railly Hugo",
      url: "https://www.railly.dev",
    },
    {
      "@type": "WebSite",
      "@id": `${SITE_URL}/#website`,
      name: "hoja",
      alternateName: "hoja.crafter.run",
      url: SITE_URL,
      publisher: { "@id": "https://crafter.run/#organization" },
    },
    {
      "@type": "SoftwareApplication",
      "@id": `${SITE_URL}/#app`,
      name: "hoja",
      alternateName: "hoja.crafter.run",
      disambiguatingDescription:
        "Open-source Rust terminal PDF, arXiv, and live Markdown/LaTeX reader for Ghostty and Rex using the Kitty Graphics Protocol and OKLab theme recoloring.",
      url: SITE_URL,
      applicationCategory: "DeveloperApplication",
      operatingSystem: "macOS, Linux",
      softwareVersion: "0.1.0",
      isAccessibleForFree: true,
      license: "https://opensource.org/licenses/MIT",
      codeRepository: "https://github.com/crafter-station/hoja",
      offers: {
        "@type": "Offer",
        price: "0",
        priceCurrency: "USD",
      },
      author: { "@id": "https://www.railly.dev/#person" },
      publisher: { "@id": "https://crafter.run/#organization" },
    },
    {
      "@type": "SoftwareSourceCode",
      "@id": `${SITE_URL}/#source`,
      name: "hoja",
      codeRepository: "https://github.com/crafter-station/hoja",
      programmingLanguage: "Rust",
      license: "https://opensource.org/licenses/MIT",
      author: { "@id": "https://www.railly.dev/#person" },
      publisher: { "@id": "https://crafter.run/#organization" },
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
        alt: "hoja — Papers that belong in terminal glass",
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

export default function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode;
}>) {
  return (
    <html
      lang="en"
      className={`${instrumentSerif.variable} ${geist.variable} ${geistMono.variable}`}
    >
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
