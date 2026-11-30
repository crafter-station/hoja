import { VERSION } from "@/lib/site-copy";
import { ImageResponse } from "next/og";

export const runtime = "edge";

export async function GET(request: Request) {
  const { searchParams } = new URL(request.url);
  const rawTitle =
    searchParams.get("title") ?? "Open anything. With your agent.";
  const rawEyebrow =
    searchParams.get("eyebrow") ?? `TERMINAL READING DESK · v${VERSION}`;

  const title = rawTitle.slice(0, 96);
  const eyebrow = rawEyebrow.slice(0, 64).toUpperCase();

  return new ImageResponse(
    <div
      style={{
        width: "100%",
        height: "100%",
        display: "flex",
        flexDirection: "column",
        justifyContent: "space-between",
        padding: "64px 72px",
        background:
          "radial-gradient(circle at 82% 18%, #221c18 0%, #0b0b0e 62%)",
        color: "#f4f4f5",
        fontFamily: "system-ui, -apple-system, sans-serif",
        position: "relative",
      }}
    >
      <div
        style={{
          position: "absolute",
          top: 0,
          left: 0,
          right: 0,
          height: "4px",
          background: "#f97316",
        }}
      />

      <div
        style={{
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
        }}
      >
        <div
          style={{
            display: "flex",
            alignItems: "center",
            gap: "14px",
            fontSize: "28px",
            fontWeight: 700,
            letterSpacing: "-0.02em",
          }}
        >
          <div
            style={{
              width: "36px",
              height: "42px",
              borderRadius: "6px",
              border: "2px solid #f4f4f5",
              display: "flex",
              alignItems: "center",
              justifyContent: "center",
              color: "#f97316",
              fontSize: "20px",
              fontWeight: 700,
            }}
          >
            h
          </div>
          <span>hoja</span>
        </div>

        <div
          style={{
            display: "flex",
            padding: "8px 16px",
            borderRadius: "999px",
            border: "1px solid rgba(249,115,22,0.45)",
            background: "rgba(249,115,22,0.12)",
            color: "#fb923c",
            fontSize: "16px",
            letterSpacing: "0.08em",
            textTransform: "uppercase",
          }}
        >
          {`v${VERSION} · MIT · RUST`}
        </div>
      </div>

      <div
        style={{
          display: "flex",
          flexDirection: "column",
          gap: "20px",
          maxWidth: "980px",
        }}
      >
        <div
          style={{
            display: "flex",
            alignItems: "center",
            gap: "12px",
            fontSize: "18px",
            letterSpacing: "0.1em",
            color: "#fb923c",
          }}
        >
          <div
            style={{
              width: "24px",
              height: "2px",
              background: "#f97316",
            }}
          />
          <span>{eyebrow}</span>
        </div>

        <div
          style={{
            fontSize: title.length > 48 ? "56px" : "68px",
            lineHeight: 1.06,
            letterSpacing: "-0.03em",
            fontWeight: 600,
            color: "#f4f4f5",
          }}
        >
          {title}
        </div>
      </div>

      <div
        style={{
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          borderTop: "1px solid rgba(244,244,245,0.12)",
          paddingTop: "24px",
          fontSize: "18px",
          color: "#a1a1aa",
          letterSpacing: "0.04em",
        }}
      >
        <span>PDF · arXiv · Web · EPUB · Typst · LaTeX · Coding Agents</span>
        <span style={{ color: "#f4f4f5" }}>hoja.crafter.run</span>
      </div>
    </div>,
    {
      width: 1200,
      height: 630,
    },
  );
}
