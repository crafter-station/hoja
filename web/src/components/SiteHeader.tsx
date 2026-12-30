"use client";

import { GITHUB_URL } from "@/lib/site-copy";
import Link from "next/link";
import { usePathname } from "next/navigation";
import type { ReactNode } from "react";
import { HojaMark } from "./HojaMark";
import { ThemeToggle } from "./ThemeToggle";

type LenisScroll = { scrollTo: (target: number) => void };

function scrollToTop() {
  const lenis = (window as Window & { __lenis?: LenisScroll }).__lenis;
  if (lenis) {
    lenis.scrollTo(0);
    return;
  }
  window.scrollTo({ top: 0, behavior: "smooth" });
}

export function SiteHeader({ chapterSlot }: { chapterSlot?: ReactNode }) {
  const pathname = usePathname();
  const isHome = pathname === "/";
  const isDocs = pathname === "/docs" || pathname.startsWith("/docs/");

  const brand = (
    <>
      <HojaMark size={22} />
      <span className="site-brand-word">hoja</span>
    </>
  );

  return (
    <header className="site-header">
      {isHome ? (
        <button
          type="button"
          className="site-brand"
          onClick={scrollToTop}
          aria-label="Scroll to the top of hoja"
        >
          {brand}
        </button>
      ) : (
        <Link className="site-brand" href="/" aria-label="hoja home">
          {brand}
        </Link>
      )}

      <div className="site-header-right">
        {chapterSlot ? (
          <div className="site-chapter-slot">{chapterSlot}</div>
        ) : null}
        <nav className="site-nav" aria-label="Primary">
          {isHome ? null : (
            <Link className="site-nav-link" href="/">
              Demo
            </Link>
          )}
          <Link
            className="site-nav-link site-nav-link-mac"
            href="/mac"
            aria-current={pathname === "/mac" ? "page" : undefined}
          >
            <span className="site-nav-dot" aria-hidden="true" />
            macOS
          </Link>
          <Link
            className="site-nav-link"
            href="/docs"
            aria-current={isDocs ? "page" : undefined}
          >
            Docs
          </Link>
          <Link
            className="site-nav-link"
            href="/compare"
            aria-current={pathname === "/compare" ? "page" : undefined}
          >
            Compare
          </Link>
          <Link
            className="site-nav-link"
            href="/about"
            aria-current={pathname === "/about" ? "page" : undefined}
          >
            About
          </Link>
          <a
            className="site-nav-link"
            href={GITHUB_URL}
            target="_blank"
            rel="noreferrer"
          >
            GitHub
          </a>
          <ThemeToggle />
        </nav>
      </div>
    </header>
  );
}
