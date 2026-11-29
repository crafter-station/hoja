import Link from "next/link";

export default function NotFound() {
  return (
    <main
      style={{
        minHeight: "100svh",
        display: "grid",
        placeItems: "center",
        padding: "2rem",
        background: "var(--bg)",
        color: "var(--fg)",
      }}
    >
      <div style={{ textAlign: "center", maxWidth: "30rem" }}>
        <p className="eyebrow" style={{ justifyContent: "center" }}>
          404 · Page Not Found
        </p>
        <h1 className="chapter-title" style={{ marginTop: "0.75rem" }}>
          This sheet is <em>not in the bundle.</em>
        </h1>
        <p
          className="lead-copy"
          style={{ margin: "1rem auto 1.75rem", textAlign: "center" }}
        >
          Return to the live OKLab paper specimen and terminal reader showcase.
        </p>
        <Link
          href="/"
          className="chapter-nav-btn"
          style={{ textDecoration: "none" }}
        >
          Return to hoja.crafter.run
        </Link>
      </div>
    </main>
  );
}
