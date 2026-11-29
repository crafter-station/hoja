export function HojaMark({ size = 24 }: { size?: number }) {
  const height = Math.round(size * (64 / 56));
  return (
    <svg
      width={size}
      height={height}
      viewBox="0 0 56 64"
      fill="none"
      aria-hidden="true"
      focusable="false"
    >
      <rect
        x="6"
        y="6"
        width="44"
        height="52"
        rx="6"
        style={{ fill: "var(--mark-surface)", stroke: "var(--mark-ink)" }}
        strokeWidth="2.2"
      />
      <path
        d="M36 6V18C36 19.1046 36.8954 20 38 20H50"
        style={{ stroke: "var(--mark-ink)" }}
        strokeWidth="2.2"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path
        d="M36 6L50 20"
        style={{ stroke: "var(--mark-ink)" }}
        strokeWidth="2.2"
        strokeLinecap="round"
      />
      <path
        d="M15 26H31"
        style={{ stroke: "var(--mark-muted)" }}
        strokeWidth="2.2"
        strokeLinecap="round"
      />
      <path
        d="M15 35H25L21 39.5L25 44H15"
        style={{ stroke: "var(--accent)" }}
        strokeWidth="2.4"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path
        d="M30 39.5H40"
        style={{ stroke: "var(--mark-ink)" }}
        strokeWidth="2.2"
        strokeLinecap="round"
      />
      <path
        d="M15 50H35"
        style={{ stroke: "var(--mark-faint)" }}
        strokeWidth="2.2"
        strokeLinecap="round"
      />
    </svg>
  );
}
