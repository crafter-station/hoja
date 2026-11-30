import { HojaExperience } from "@/components/HojaExperience";
import { SiteFooter } from "@/components/SiteFooter";
import { buildPageMetadata } from "@/lib/seo";
import { DESCRIPTION, TITLE } from "@/lib/site-copy";

export const metadata = buildPageMetadata({
  title: TITLE,
  description: DESCRIPTION,
  path: "/",
  type: "website",
});

export default function HomePage() {
  return (
    <main>
      <HojaExperience />
      <div className="landing-footer-band" id="directory">
        <div className="docs-shell">
          <SiteFooter showBrand />
        </div>
      </div>
    </main>
  );
}
