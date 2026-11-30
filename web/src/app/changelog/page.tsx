import { EditorialPage } from "@/components/EditorialPage";
import { CHANGELOG_DOC } from "@/lib/content";
import { buildPageMetadata } from "@/lib/seo";

export const metadata = buildPageMetadata({
  title: CHANGELOG_DOC.metaTitle,
  description: CHANGELOG_DOC.description,
  path: CHANGELOG_DOC.path,
  ogImage: `/api/og?title=${encodeURIComponent("What shipped in hoja.")}&eyebrow=${encodeURIComponent(CHANGELOG_DOC.eyebrow)}`,
  ogAlt: `${CHANGELOG_DOC.metaTitle} | hoja`,
});

export default function ChangelogPage() {
  return <EditorialPage doc={CHANGELOG_DOC} navMode="standalone" />;
}
