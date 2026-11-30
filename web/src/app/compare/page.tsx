import { EditorialPage } from "@/components/EditorialPage";
import { COMPARE_DOC } from "@/lib/content";
import { buildPageMetadata } from "@/lib/seo";

export const metadata = buildPageMetadata({
  title: COMPARE_DOC.metaTitle,
  description: COMPARE_DOC.description,
  path: COMPARE_DOC.path,
  ogImage: `/api/og?title=${encodeURIComponent("How hoja compares, honestly.")}&eyebrow=${encodeURIComponent(COMPARE_DOC.eyebrow)}`,
  ogAlt: `${COMPARE_DOC.metaTitle} | hoja`,
});

export default function ComparePage() {
  return <EditorialPage doc={COMPARE_DOC} navMode="standalone" />;
}
