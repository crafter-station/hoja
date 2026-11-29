"use client";

import { useCallback, useEffect, useState } from "react";
import type { ReactNode } from "react";

type ThemePref = "system" | "dark" | "light";
type ResolvedTheme = "dark" | "light";

export const THEME_STORAGE_KEY = "hoja-theme";
export const THEME_EVENT = "hoja:theme";

function isPref(value: string | null): value is ThemePref {
  return value === "system" || value === "dark" || value === "light";
}

function storedPref(): ThemePref {
  try {
    const value = window.localStorage.getItem(THEME_STORAGE_KEY);
    return isPref(value) ? value : "system";
  } catch {
    return "system";
  }
}

function prefersLight(): boolean {
  return window.matchMedia("(prefers-color-scheme: light)").matches;
}

function resolve(pref: ThemePref): ResolvedTheme {
  if (pref === "dark" || pref === "light") return pref;
  return prefersLight() ? "light" : "dark";
}

function apply(pref: ThemePref) {
  const resolved = resolve(pref);
  const root = document.documentElement;
  root.dataset.theme = resolved;
  root.dataset.themePref = pref;
  root.style.colorScheme = resolved;
  window.dispatchEvent(
    new CustomEvent(THEME_EVENT, { detail: { pref, resolved } }),
  );
}

const OPTIONS: {
  id: ThemePref;
  label: string;
  path: ReactNode;
}[] = [
  {
    id: "system",
    label: "System theme",
    path: (
      <>
        <rect x="2" y="3" width="12" height="8" rx="1.4" />
        <path d="M5.6 13.6h4.8" />
        <path d="M8 11v2.6" />
      </>
    ),
  },
  {
    id: "dark",
    label: "Dark theme",
    path: <path d="M12.9 9.7A5.5 5.5 0 0 1 6.3 3.1a5.6 5.6 0 1 0 6.6 6.6Z" />,
  },
  {
    id: "light",
    label: "Light theme",
    path: (
      <>
        <circle cx="8" cy="8" r="2.7" />
        <path d="M8 1.2v1.5M8 13.3v1.5M1.2 8h1.5M13.3 8h1.5M3.2 3.2l1 1M11.8 11.8l1 1M12.8 3.2l-1 1M4.2 11.8l-1 1" />
      </>
    ),
  },
];

export function ThemeToggle() {
  const [pref, setPref] = useState<ThemePref>("system");

  useEffect(() => {
    const current = storedPref();
    setPref(current);
    apply(current);

    const media = window.matchMedia("(prefers-color-scheme: light)");
    const onChange = () => {
      if (storedPref() === "system") apply("system");
    };
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, []);

  const select = useCallback((next: ThemePref) => {
    try {
      window.localStorage.setItem(THEME_STORAGE_KEY, next);
    } catch {
      // Storage can be blocked; the session still applies the choice.
    }
    setPref(next);
    apply(next);
  }, []);

  return (
    <fieldset className="theme-toggle" aria-label="Color theme">
      {OPTIONS.map((option) => (
        <button
          key={option.id}
          type="button"
          className="theme-toggle-btn"
          aria-label={option.label}
          aria-pressed={pref === option.id}
          title={option.label}
          onClick={() => select(option.id)}
        >
          <svg
            width="14"
            height="14"
            viewBox="0 0 16 16"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.5"
            strokeLinecap="round"
            strokeLinejoin="round"
            aria-hidden="true"
            focusable="false"
          >
            {option.path}
          </svg>
        </button>
      ))}
    </fieldset>
  );
}
