"use client";

import { useCallback, useEffect, useRef, useState } from "react";

const COMMANDS = new Set([
  "hoja",
  "brew",
  "cargo",
  "bun",
  "bunx",
  "npx",
  "npm",
  "curl",
  "sh",
  "rex",
  "cd",
  "mkdir",
  "export",
  "gh",
  "git",
]);

type Token = { text: string; kind: string };

function tokenKind(token: string, isFirstWord: boolean): string {
  if (token.startsWith("#")) {
    return "comment";
  }
  if (token.startsWith("--") || /^-[A-Za-z0-9]/.test(token)) {
    return "flag";
  }
  if (token.startsWith('"') || token.startsWith("'")) {
    return "str";
  }
  if (isFirstWord && COMMANDS.has(token)) {
    return "cmd";
  }
  return "plain";
}

function tokenizeLine(line: string): Token[] {
  if (line.trim().length === 0) {
    return [{ text: " ", kind: "plain" }];
  }
  let firstWordSeen = false;
  let inComment = false;
  return line
    .split(/(\s+)/)
    .filter((token) => token.length > 0)
    .map((text) => {
      if (inComment) {
        return { text, kind: "comment" };
      }
      if (/^\s+$/.test(text)) {
        return { text, kind: "plain" };
      }
      const kind = tokenKind(text, !firstWordSeen);
      firstWordSeen = true;
      if (kind === "comment") {
        inComment = true;
      }
      return { text, kind };
    });
}

function CodeLine({ line }: { line: string }) {
  const tokens = tokenizeLine(line);
  return (
    <span className="docs-code-line">
      {tokens.map((token, index) => (
        <span className={`tok-${token.kind}`} key={`${index}-${token.text}`}>
          {token.text}
        </span>
      ))}
    </span>
  );
}

export default function DocsCopyBlock({
  code,
  label,
  lang = "shell",
}: {
  code: string;
  label?: string;
  lang?: string;
}) {
  const [copied, setCopied] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    return () => {
      if (timer.current) {
        clearTimeout(timer.current);
      }
    };
  }, []);

  const copy = useCallback(async () => {
    let ok = false;
    try {
      await navigator.clipboard.writeText(code);
      ok = true;
    } catch {
      const area = document.createElement("textarea");
      area.value = code;
      area.setAttribute("readonly", "");
      area.style.position = "fixed";
      area.style.opacity = "0";
      document.body.appendChild(area);
      area.select();
      try {
        ok = document.execCommand("copy");
      } catch {
        ok = false;
      }
      document.body.removeChild(area);
    }
    setCopied(ok);
    if (timer.current) {
      clearTimeout(timer.current);
    }
    timer.current = setTimeout(() => setCopied(false), 1600);
  }, [code]);

  return (
    <figure className="docs-code" data-lang={lang}>
      <figcaption className="docs-code-head">
        <span>{label ?? lang}</span>
        <button
          aria-label={`Copy ${label ?? lang} to clipboard`}
          className={copied ? "docs-copy-btn copied" : "docs-copy-btn"}
          onClick={copy}
          type="button"
        >
          {copied ? "Copied" : "Copy"}
        </button>
      </figcaption>
      <pre>
        <code>
          {code.split("\n").map((line, index) => (
            <CodeLine key={`${index}-${line.slice(0, 12)}`} line={line} />
          ))}
        </code>
      </pre>
    </figure>
  );
}
