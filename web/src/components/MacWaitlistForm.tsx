"use client";

import { type FormEvent, useEffect, useState } from "react";

type Status =
  | { kind: "idle" }
  | { kind: "submitting" }
  | { kind: "success"; message: string; alreadyJoined: boolean }
  | { kind: "error"; message: string };

export function MacWaitlistForm({
  source = "mac-page",
}: {
  source?: string;
}) {
  const [email, setEmail] = useState("");
  const [refTag, setRefTag] = useState("organic");
  const [status, setStatus] = useState<Status>({ kind: "idle" });

  useEffect(() => {
    try {
      const params = new URLSearchParams(window.location.search);
      const r = params.get("ref") ?? params.get("utm_source");
      if (r) setRefTag(r);
    } catch {
      // ignore
    }
  }, []);

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const trimmed = email.trim();
    if (!trimmed) {
      setStatus({ kind: "error", message: "Enter your email address." });
      return;
    }

    setStatus({ kind: "submitting" });
    try {
      const res = await fetch("/api/waitlist", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ email: trimmed, source, ref: refTag }),
      });
      const data = (await res.json()) as {
        ok?: boolean;
        alreadyJoined?: boolean;
        message?: string;
      };

      if (!res.ok || !data.ok) {
        setStatus({
          kind: "error",
          message:
            data.message ?? "Could not join right now. Please try again.",
        });
        return;
      }

      setStatus({
        kind: "success",
        alreadyJoined: Boolean(data.alreadyJoined),
        message:
          data.message ?? "You are on the Hoja for macOS early access list.",
      });
      setEmail("");
    } catch {
      setStatus({
        kind: "error",
        message: "Network error. Please try again in a moment.",
      });
    }
  }

  return (
    <div className="mac-waitlist-wrap">
      <form className="mac-waitlist-form" onSubmit={handleSubmit} noValidate>
        <label htmlFor="hoja-mac-email" className="sr-only">
          Email address
        </label>
        <input
          id="hoja-mac-email"
          name="email"
          type="email"
          autoComplete="email"
          inputMode="email"
          placeholder="you@domain.com"
          value={email}
          onChange={(e) => {
            setEmail(e.target.value);
            if (status.kind === "error") setStatus({ kind: "idle" });
          }}
          disabled={status.kind === "submitting"}
          className="mac-waitlist-input"
          required
        />
        <button
          type="submit"
          disabled={status.kind === "submitting"}
          className="mac-waitlist-btn"
        >
          {status.kind === "submitting" ? "Joining…" : "Join waitlist"}
        </button>
      </form>

      <div className="mac-waitlist-meta" aria-live="polite">
        {status.kind === "success" ? (
          <p className="mac-waitlist-status" data-tone="ok">
            {status.message}
          </p>
        ) : status.kind === "error" ? (
          <p className="mac-waitlist-status" data-tone="err">
            {status.message}
          </p>
        ) : (
          <p className="mac-waitlist-note">
            Apple Silicon (macOS 14+). One email when the notarized DMG drops,
            with early launch pricing. Zero spam.
          </p>
        )}
      </div>
    </div>
  );
}
