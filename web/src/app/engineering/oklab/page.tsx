import { EditorialPage } from "@/components/EditorialPage";
import { OKLAB_DOC } from "@/lib/content";
import { buildPageMetadata } from "@/lib/seo";

export const metadata = buildPageMetadata({
  title: OKLAB_DOC.metaTitle,
  description: OKLAB_DOC.description,
  path: OKLAB_DOC.path,
  ogImage: `/api/og?title=${encodeURIComponent("Dark mode PDFs without inverting colors.")}&eyebrow=${encodeURIComponent(OKLAB_DOC.eyebrow)}`,
  ogAlt: `${OKLAB_DOC.metaTitle} | hoja`,
});

export default function OklabEngineeringPage() {
  return <EditorialPage doc={OKLAB_DOC} navMode="standalone" />;
}
