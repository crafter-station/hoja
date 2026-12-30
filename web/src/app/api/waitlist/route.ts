import { createHash } from "node:crypto";
import { neon } from "@neondatabase/serverless";
import { NextResponse } from "next/server";
import { Resend } from "resend";

const EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const TAG_RE = /[^a-z0-9_-]/g;

function cleanTag(value: unknown, fallback: string): string {
  if (typeof value !== "string") return fallback;
  const cleaned = value.trim().toLowerCase().replace(TAG_RE, "").slice(0, 40);
  return cleaned.length > 0 ? cleaned : fallback;
}

function sha256Hex(value: string): string {
  return createHash("sha256").update(value).digest("hex");
}

function isSuppressed(email: string): boolean {
  const raw = process.env.MAIL_SUPPRESS;
  if (!raw) return false;
  const target = sha256Hex(email);
  return raw
    .split(",")
    .map((item) => item.trim().toLowerCase())
    .filter(Boolean)
    .includes(target);
}

function buildConfirmationHtml(): string {
  return `<!doctype html>
<html lang="en">
  <body style="margin:0;padding:32px 16px;background:#f6f5f0;color:#141418;font-family:-apple-system,BlinkMacSystemFont,'Helvetica Neue',sans-serif;line-height:1.55;">
    <div style="max-width:520px;margin:0 auto;background:#ffffff;border:1px solid rgba(20,20,24,0.12);border-radius:12px;padding:28px 28px 24px;">
      <p style="margin:0 0 12px;font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:12px;letter-spacing:0.06em;text-transform:uppercase;color:#ea580c;">hoja for macOS</p>
      <h1 style="margin:0 0 14px;font-family:Georgia,serif;font-weight:400;font-size:28px;line-height:1.15;color:#141418;">You are on the early access list.</h1>
      <p style="margin:0 0 14px;font-size:15px;color:#3f3f46;">
        Thanks for signing up for <strong>Hoja.app</strong>, the native macOS 120 FPS Metal spatial desk for long PDFs, textbooks, and papers.
      </p>
      <p style="margin:0 0 14px;font-size:15px;color:#3f3f46;">
        When the notarized Apple Silicon DMG drops, we will send you one email with the download link and your early launch discount for the one-time 1.x license. No subscription, no account required.
      </p>
      <p style="margin:0 0 20px;font-size:14px;color:#52525b;">
        In the meantime, the terminal reader is MIT-licensed and free forever:
        <a href="https://hoja.crafter.run/docs" style="color:#ea580c;text-decoration:underline;">hoja.crafter.run/docs</a>
      </p>
      <p style="margin:0;font-size:12px;color:#71717a;border-top:1px solid rgba(20,20,24,0.09);padding-top:14px;">
        Built at Crafter Station. Reply with "unsubscribe" if you ever want off this list.
      </p>
    </div>
  </body>
</html>`;
}

function buildConfirmationText(): string {
  return [
    "You are on the Hoja for macOS early access list.",
    "",
    "When the notarized Apple Silicon DMG drops, we will send you one email with the download link and your early launch discount for the one-time 1.x license. No subscription, no account required.",
    "",
    "In the meantime, the terminal CLI is MIT-licensed and free forever: https://hoja.crafter.run/docs",
    "",
    'Built at Crafter Station. Reply with "unsubscribe" if you ever want off this list.',
  ].join("\n");
}

async function syncResendTopic(
  resend: Resend,
  email: string,
  topicId: string,
): Promise<string | null> {
  const created = await resend.contacts.create({
    email,
    unsubscribed: false,
    topics: [{ id: topicId, subscription: "opt_in" }],
  });

  if (!created.error && created.data?.id) {
    return created.data.id;
  }

  const existing = await resend.contacts.get({ email });
  if (!existing.error && existing.data?.id) {
    const updated = await resend.contacts.topics.update({
      email,
      topics: [{ id: topicId, subscription: "opt_in" }],
    });
    if (updated.error) {
      console.error(
        "[hoja waitlist] resend topic update error:",
        updated.error.message,
      );
    }
    return existing.data.id;
  }

  if (created.error) {
    console.error(
      "[hoja waitlist] resend contact create error:",
      created.error.message,
    );
  }
  return null;
}

export async function GET() {
  const databaseUrl = process.env.DATABASE_URL;
  if (!databaseUrl) {
    return NextResponse.json({ count: 0 }, { status: 200 });
  }
  try {
    const sql = neon(databaseUrl);
    const rows = await sql`SELECT COUNT(*)::int AS count FROM hoja_waitlist`;
    const count = Number(rows[0]?.count ?? 0);
    return NextResponse.json(
      { count },
      {
        status: 200,
        headers: {
          "Cache-Control": "public, s-maxage=60, stale-while-revalidate=120",
        },
      },
    );
  } catch (err) {
    console.error("[hoja waitlist] count error:", err);
    return NextResponse.json({ count: 0 }, { status: 200 });
  }
}

export async function POST(req: Request) {
  try {
    const body = (await req.json()) as {
      email?: unknown;
      source?: unknown;
      ref?: unknown;
    };

    const email =
      typeof body.email === "string" ? body.email.trim().toLowerCase() : "";
    if (!EMAIL_RE.test(email) || email.length > 160) {
      return NextResponse.json(
        { ok: false, message: "Please enter a valid email address." },
        { status: 400 },
      );
    }

    if (isSuppressed(email)) {
      return NextResponse.json({
        ok: true,
        alreadyJoined: false,
        message: "You are on the Hoja for macOS early access list.",
      });
    }

    const databaseUrl = process.env.DATABASE_URL;
    const resendKey = process.env.RESEND_API_KEY;
    const topicId = process.env.RESEND_HOJA_TOPIC_ID;

    if (!databaseUrl && (!resendKey || !topicId)) {
      return NextResponse.json(
        {
          ok: false,
          code: "waitlist_unconfigured",
          message: "Waitlist backend is not configured yet.",
        },
        { status: 503 },
      );
    }

    const source = cleanTag(body.source, "mac-page");
    const ref = cleanTag(body.ref, "organic");

    let isNewSignup = true;
    let resendContactId: string | null = null;

    if (databaseUrl) {
      const sql = neon(databaseUrl);
      const inserted = await sql`
        INSERT INTO hoja_waitlist (email, source, ref, platform)
        VALUES (${email}, ${source}, ${ref}, 'macos')
        ON CONFLICT (email) DO NOTHING
        RETURNING id
      `;
      isNewSignup = inserted.length > 0;
    }

    if (resendKey && topicId) {
      const resend = new Resend(resendKey);
      resendContactId = await syncResendTopic(resend, email, topicId);

      if (databaseUrl && resendContactId) {
        const sql = neon(databaseUrl);
        await sql`
          UPDATE hoja_waitlist
          SET resend_contact_id = ${resendContactId}
          WHERE email = ${email} AND resend_contact_id IS NULL
        `;
      }

      if (isNewSignup) {
        const from =
          process.env.WAITLIST_FROM_EMAIL ?? "Hoja <hoja@updates.railly.dev>";
        const idempotencyKey = `hoja-mac-waitlist/${sha256Hex(email).slice(0, 24)}`;
        const sent = await resend.emails.send(
          {
            from,
            to: [email],
            subject: "You are on the Hoja for macOS waitlist",
            html: buildConfirmationHtml(),
            text: buildConfirmationText(),
          },
          { idempotencyKey },
        );
        if (sent.error) {
          console.error(
            "[hoja waitlist] confirmation email error:",
            sent.error.message,
          );
        }
      }
    }

    if (!isNewSignup) {
      return NextResponse.json({
        ok: true,
        alreadyJoined: true,
        message:
          "You are already on the Hoja for macOS list. We will email you when the notarized DMG drops.",
      });
    }

    return NextResponse.json({
      ok: true,
      alreadyJoined: false,
      message: "You are on the list. Check your inbox for confirmation.",
    });
  } catch (err) {
    console.error("[hoja waitlist] POST error:", err);
    return NextResponse.json(
      {
        ok: false,
        message: "Could not save your email right now. Please try again.",
      },
      { status: 500 },
    );
  }
}
