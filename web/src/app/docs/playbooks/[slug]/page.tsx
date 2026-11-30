import { EditorialPage } from "@/components/EditorialPage";
import { PLAYBOOK_PAGES } from "@/lib/content";
import { buildPageMetadata } from "@/lib/seo";
import type { Metadata } from "next";
import { notFound } from "next/navigation";

export function generateStaticParams() {
  return Object.keys(PLAYBOOK_PAGES).map((slug) => ({ slug }));
}

export async function generateMetadata({
  params,
}: {
  params: Promise<{ slug: string }>;
}): Promise<Metadata> {
  const { slug } = await params;
  const doc = PLAYBOOK_PAGES[slug];
  if (!doc) return {};
  return buildPageMetadata({
    title: doc.metaTitle,
    description: doc.description,
    path: doc.path,
    ogImage: `/api/og?title=${encodeURIComponent(doc.metaTitle)}&eyebrow=${encodeURIComponent(doc.eyebrow)}`,
    ogAlt: `${doc.metaTitle} | hoja`,
  });
}

export default async function PlaybookPage({
  params,
}: {
  params: Promise<{ slug: string }>;
}) {
  const { slug } = await params;
  const doc = PLAYBOOK_PAGES[slug];
  if (!doc) notFound();
  return <EditorialPage doc={doc} navMode="docs" />;
}
