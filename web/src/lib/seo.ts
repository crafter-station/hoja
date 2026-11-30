import type { Metadata } from "next";
import {
  ENTITY_IDS,
  LAST_MODIFIED,
  OG_ALT,
  SITE_URL,
  VERSION,
} from "./site-copy";

export interface PageMetaInput {
  title: string;
  description: string;
  path: string;
  type?: "website" | "article";
  ogImage?: string;
  ogAlt?: string;
}

export function buildPageMetadata({
  title,
  description,
  path,
  type = "article",
  ogImage = "/og.png",
  ogAlt = OG_ALT,
}: PageMetaInput): Metadata {
  const fullTitle = path === "/" ? title : `${title} | hoja`;
  const url = path === "/" ? SITE_URL : `${SITE_URL}${path}`;

  return {
    title: path === "/" ? { absolute: title } : title,
    description,
    alternates: {
      canonical: path,
    },
    openGraph: {
      title: fullTitle,
      description,
      url,
      siteName: "hoja",
      type,
      images: [
        {
          url: ogImage,
          width: 1200,
          height: 630,
          alt: ogAlt,
        },
      ],
    },
    twitter: {
      card: "summary_large_image",
      title: fullTitle,
      description,
      images: [ogImage],
    },
  };
}

export interface BreadcrumbItem {
  name: string;
  path: string;
}

export function buildBreadcrumbSchema(id: string, items: BreadcrumbItem[]) {
  return {
    "@type": "BreadcrumbList",
    "@id": id,
    itemListElement: items.map((item, idx) => ({
      "@type": "ListItem",
      position: idx + 1,
      name: item.name,
      item: item.path === "/" ? SITE_URL : `${SITE_URL}${item.path}`,
    })),
  };
}

export function buildTechArticleGraph({
  path,
  title,
  headline,
  description,
  breadcrumbs,
}: {
  path: string;
  title: string;
  headline: string;
  description: string;
  breadcrumbs: BreadcrumbItem[];
}) {
  const pageId = `${SITE_URL}${path}#page`;
  const breadcrumbId = `${SITE_URL}${path}#breadcrumb`;
  const url = `${SITE_URL}${path}`;

  return {
    "@context": "https://schema.org",
    "@graph": [
      {
        "@type": "TechArticle",
        "@id": pageId,
        headline,
        name: `${title} | hoja`,
        description,
        url,
        inLanguage: "en",
        isPartOf: { "@id": ENTITY_IDS.website },
        mainEntityOfPage: { "@id": pageId },
        about: { "@id": ENTITY_IDS.app },
        breadcrumb: { "@id": breadcrumbId },
        author: { "@id": ENTITY_IDS.person },
        publisher: { "@id": ENTITY_IDS.organization },
        version: VERSION,
        dateModified: LAST_MODIFIED,
        dependencies:
          "macOS or Linux terminal with Kitty Graphics Protocol and OSC 10/11 support",
      },
      buildBreadcrumbSchema(breadcrumbId, breadcrumbs),
    ],
  };
}
