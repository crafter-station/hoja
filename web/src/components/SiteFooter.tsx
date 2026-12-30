import {
  DOCS_SUBROUTES,
  INTEGRATION_ROUTES,
  PLAYBOOK_ROUTES,
} from "@/lib/routes";
import { CANONICAL_ONE_LINER, GITHUB_URL, VERSION } from "@/lib/site-copy";
import Link from "next/link";
import { HojaMark } from "./HojaMark";

export function SiteFooter({
  markdownPath,
  showBrand = false,
}: {
  markdownPath?: string;
  showBrand?: boolean;
}) {
  return (
    <footer className="site-footer">
      {showBrand ? (
        <div className="site-footer-brand">
          <div className="site-footer-wordmark">
            <HojaMark size={22} />
            <span>hoja</span>
            <span className="site-footer-version">v{VERSION} · MIT</span>
          </div>
          <p className="site-footer-tagline">{CANONICAL_ONE_LINER}</p>
        </div>
      ) : null}

      <div className="site-footer-grid">
        <div className="site-footer-col">
          <p className="site-footer-heading">Docs</p>
          <ul className="site-footer-list">
            <li>
              <Link href="/docs">Quick start</Link>
            </li>
            {DOCS_SUBROUTES.map((route) => (
              <li key={route.path}>
                <Link href={route.path}>{route.label}</Link>
              </li>
            ))}
          </ul>
        </div>

        <div className="site-footer-col">
          <p className="site-footer-heading">Playbooks</p>
          <ul className="site-footer-list">
            {PLAYBOOK_ROUTES.map((route) => (
              <li key={route.path}>
                <Link href={route.path}>{route.label}</Link>
              </li>
            ))}
          </ul>
        </div>

        <div className="site-footer-col">
          <p className="site-footer-heading">Works With</p>
          <ul className="site-footer-list">
            {INTEGRATION_ROUTES.map((route) => (
              <li key={route.path}>
                <Link href={route.path}>{route.label}</Link>
              </li>
            ))}
          </ul>
        </div>

        <div className="site-footer-col">
          <p className="site-footer-heading">Project</p>
          <ul className="site-footer-list">
            <li>
              <Link href="/">Interactive demo</Link>
            </li>
            <li>
              <Link href="/mac">Hoja for macOS (Waitlist)</Link>
            </li>
            <li>
              <Link href="/compare">Compare</Link>
            </li>
            <li>
              <Link href="/engineering/oklab">OKLab Ink Transfer</Link>
            </li>
            <li>
              <Link href="/changelog">Changelog</Link>
            </li>
            <li>
              <Link href="/about">About &amp; FAQ</Link>
            </li>
            <li>
              <a href="/llms.txt">llms.txt</a>
            </li>
            <li>
              <a href="/llms-full.txt">llms-full.txt</a>
            </li>
            {markdownPath ? (
              <li>
                <a href={markdownPath}>This page (.md)</a>
              </li>
            ) : null}
            <li>
              <a href={GITHUB_URL} target="_blank" rel="noreferrer">
                GitHub
              </a>
            </li>
            <li>
              <a href="https://crafter.run" target="_blank" rel="noreferrer">
                Crafter Station
              </a>
            </li>
          </ul>
        </div>
      </div>

      <div className="site-footer-bottom">
        <span>hoja v{VERSION} · MIT · Built at Crafter Station</span>
        <div className="site-footer-meta-links">
          <a href="/llms.txt">llms.txt</a>
          <a href="/sitemap.xml">sitemap.xml</a>
          <a href={GITHUB_URL} target="_blank" rel="noreferrer">
            crafter-station/hoja
          </a>
        </div>
      </div>
    </footer>
  );
}
