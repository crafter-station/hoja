#set page(
  paper: "us-letter",
  margin: (left: 1.16in, right: 1.06in, top: 0.50in, bottom: 0.48in),
  fill: rgb("#ffffff"),
  background: {
    place(
      left + horizon,
      dx: 0.28in,
      dy: -0.20in,
      rotate(
        -90deg,
        reflow: true,
        text(
          font: "New Computer Modern",
          size: 13pt,
          fill: rgb("#8a8a93"),
          tracking: 0.045em,
          "arXiv:2611.00402v1  [cs.GR]  29 Nov 2026"
        )
      )
    )
  },
  footer: align(center, text(font: "New Computer Modern", size: 8.5pt, fill: rgb("#52525b"), "1"))
)

#set text(font: "New Computer Modern", size: 9.0pt, fill: rgb("#111113"), lang: "en")
#set par(justify: true, leading: 0.46em, first-line-indent: 0pt)
#set heading(numbering: "1")
#show heading.where(level: 1): it => {
  v(0.32em)
  block(sticky: true, text(weight: "bold", size: 10.3pt, it))
  v(0.14em)
}

// NeurIPS double-rule title header
#line(length: 100%, stroke: 1.8pt + rgb("#18181b"))
#v(0.30em)
#align(center)[
  #text(size: 15.6pt, weight: "bold", tracking: -0.015em)[
    Perceptual OKLab Ink Transfer for Typeset Papers
  ]
  #v(0.30em)
  #line(length: 100%, stroke: 0.55pt + rgb("#18181b"))
  #v(0.38em)
  #text(size: 9.5pt, weight: "bold")[Crafter Station Systems Group] \
  #v(0.08em)
  #text(size: 8.1pt, fill: rgb("#3f3f46"))[`hoja` Technical Specimen #sym.dot.c `v0.1.0` #sym.dot.c `crafter.run`]
]
#v(0.28em)

// Abstract
#pad(x: 0.36in)[
  #align(center, text(weight: "bold", size: 9.2pt)[Abstract])
  #v(0.12em)
  #set par(leading: 0.46em)
  #text(size: 8.4pt)[
    Reading dense LaTeX papers beside a coding agent inside a dark terminal breaks down under text extraction (which destroys notation) and naive RGB inversion (which turns red plots cyan and corrupts photographs). We map document paper to terminal background `bg` and neutral ink to `fg` via a $64^3$ OKLab perceptual LUT driven by OSC 10/11, preserving vector hue and masking embedded raster photos while auto-cropping publication margins for split panes.
  ]
]

= Scaled Dot-Product Reference

As a canonical notation benchmark from Vaswani et al. [1], consider scaled dot-product attention over queries $Q in RR^(n times d_k)$, keys $K in RR^(m times d_k)$, and values $V in RR^(m times d_v)$. Copying text from the raw PDF layer drops fraction bars, radicals, and nested subscripts; rendering exact pixels over the Kitty Graphics Protocol keeps every glyph intact:

#v(0.28em)
#block(
  width: 100%,
  inset: (y: 0.25em),
  [
    #set math.equation(numbering: "(1)")
    #set text(size: 12.2pt)
    $ op("Attention")(Q, K, V) = op("softmax")((Q K^top) / sqrt(d_k)) V $ <eq:attention>
  ]
)
#v(0.22em)

Dragging a 3px rubber-band selection over @eq:attention writes a crisp 2#sym.times `region.png`, `selection.md`, and `meta.json` under `~/.cache/hoja/handoff/` and copies its path via OSC 52 straight into the adjacent agent pane.

= OKLab Chroma Preservation & Photo Masking

Given neutral paper lightness $L_"paper"$ and ink lightness $L_"ink"$, every unmasked pixel transfers along the terminal OKLab axis $t = op("clamp")((L_"paper" - L) \/ max(L_"paper" - L_"ink", 0.05), 0, 1)$, while chromatic strokes retain their original $(a, b)$ through $w = op("smoothstep")(0.03, 0.08, sqrt(a^2 + b^2))$ and an 8-step binary gamut clamp.

#v(0.32em)
#block(
  width: 100%,
  breakable: false,
  stroke: 0.5pt + rgb("#d4d4d8"),
  inset: 7pt,
  radius: 2pt,
  [
    #grid(
      columns: (1.02fr, 1.28fr),
      gutter: 12pt,
      align: center + horizon,
      // Left: Colored Scaled Dot-Product Attention diagram
      block(width: 100%)[
        #set text(size: 6.9pt, font: "Geist Mono")
        #stack(
          dir: ttb,
          spacing: 2.5pt,
          align(center, box(fill: rgb("#fee2e2"), stroke: 1.0pt + rgb("#dc2626"), radius: 2pt, inset: (x: 9pt, y: 2.2pt), text(fill: rgb("#b91c1c"), weight: "bold")[MatMul (V)])),
          align(center, text(size: 6.8pt, fill: rgb("#52525b"))[#sym.arrow.t]),
          align(center, box(fill: rgb("#ffedd5"), stroke: 1.0pt + rgb("#ea580c"), radius: 2pt, inset: (x: 11pt, y: 2.2pt), text(fill: rgb("#c2410c"), weight: "bold")[SoftMax])),
          align(center, text(size: 6.8pt, fill: rgb("#52525b"))[#sym.arrow.t]),
          align(center, box(fill: rgb("#dcfce7"), stroke: 1.0pt + rgb("#16a34a"), radius: 2pt, inset: (x: 9pt, y: 2.2pt), text(fill: rgb("#15803d"), weight: "bold")[Mask (opt.)])),
          align(center, text(size: 6.8pt, fill: rgb("#52525b"))[#sym.arrow.t]),
          align(center, box(fill: rgb("#dbeafe"), stroke: 1.0pt + rgb("#2563eb"), radius: 2pt, inset: (x: 8pt, y: 2.2pt), text(fill: rgb("#1d4ed8"), weight: "bold")[Scale $1/sqrt(d_k)$])),
          align(center, text(size: 6.8pt, fill: rgb("#52525b"))[#sym.arrow.t]),
          align(center, box(fill: rgb("#f3e8ff"), stroke: 1.0pt + rgb("#9333ea"), radius: 2pt, inset: (x: 9pt, y: 2.2pt), text(fill: rgb("#7e22ce"), weight: "bold")[MatMul (Q, K)]))
        )
      ],
      // Right: Colored OKLab vs Naive Inversion curves (clean, zero label collision!)
      block(width: 100%)[
        #box(width: 100%, height: 96pt)[
          #place(top + left, dx: 4pt, dy: 1pt, text(size: 6.4pt, font: "Geist Mono", fill: rgb("#52525b"))[Chroma $C$])
          // Axes
          #place(bottom + left, dx: 16pt, dy: -14pt, line(length: 178pt, stroke: 0.7pt + rgb("#3f3f46")))
          #place(bottom + left, dx: 16pt, dy: -14pt, line(end: (0pt, -68pt), stroke: 0.7pt + rgb("#3f3f46")))
          // Grid hairlines
          #place(bottom + left, dx: 16pt, dy: -36pt, line(length: 174pt, stroke: (paint: rgb("#e4e4e7"), thickness: 0.45pt, dash: "dotted")))
          #place(bottom + left, dx: 16pt, dy: -58pt, line(length: 174pt, stroke: (paint: rgb("#e4e4e7"), thickness: 0.45pt, dash: "dotted")))
          // Crimson OKLab curve (preserves hue cleanly)
          #place(bottom + left, dx: 20pt, dy: -17pt, curve(
            stroke: 1.7pt + rgb("#dc2626"),
            curve.move((0pt, 0pt)),
            curve.cubic((46pt, -5pt), (88pt, -54pt), (168pt, -62pt)),
          ))
          // Cobalt smoothstep gate curve
          #place(bottom + left, dx: 20pt, dy: -17pt, curve(
            stroke: 1.5pt + rgb("#2563eb"),
            curve.move((0pt, 0pt)),
            curve.cubic((54pt, -18pt), (104pt, -40pt), (168pt, -46pt)),
          ))
          // Amber naive inversion drift dashed reference (starts well below legend)
          #place(bottom + left, dx: 20pt, dy: -36pt, curve(
            stroke: (paint: rgb("#ea580c"), thickness: 1.25pt, dash: "dashed"),
            curve.move((0pt, 0pt)),
            curve.cubic((52pt, 4pt), (110pt, 10pt), (168pt, 16pt)),
          ))
          // Clean top-left inside-axis legend (well clear of all curves)
          #place(top + left, dx: 22pt, dy: 9pt, text(size: 6.0pt, font: "Geist Mono", fill: rgb("#dc2626"))[— OKLab ΔH = 0°])
          #place(top + left, dx: 22pt, dy: 18pt, text(size: 6.0pt, font: "Geist Mono", fill: rgb("#2563eb"))[— Chroma gate w(C)])
          #place(top + left, dx: 22pt, dy: 27pt, text(size: 6.0pt, font: "Geist Mono", fill: rgb("#ea580c"))[-- Naive invert drift])
          #place(bottom + right, dx: -4pt, dy: -1pt, text(size: 6.2pt, font: "Geist Mono", fill: rgb("#52525b"))[Input lightness $L_"in"$])
        ]
      ]
    )
    #v(0.22em)
    #text(size: 7.7pt, fill: rgb("#3f3f46"))[*Figure 1:* Scaled dot-product blocks (left) and OKLab chroma-gate curves (right). Across the terminal boundary, crimson, cobalt, emerald, and amber strokes preserve exact hue instead of inverting.]
  ]
)

#v(0.32em)

// Bottom two-column split: Latency table on left, Masked Raster Photo (Figure 2) on right
#grid(
  columns: (1.06fr, 1fr),
  gutter: 14pt,
  align: top,
  [
    #text(weight: "bold", size: 9.8pt)[3  Split-Pane Pipeline & Latency]
    #v(0.24em)
    Odd/even auto-crop strips the single-page `arXiv` margin stamp and gains 1.48#sym.times readable width in half-screen Ghostty and Rex splits.
    #v(0.35em)
    #set text(size: 7.8pt)
    #table(
      columns: (1fr, auto, auto),
      inset: (x: 5pt, y: 3.6pt),
      stroke: 0.45pt + rgb("#a1a1aa"),
      align: (left, left, right),
      [*Stage*], [*Engine*], [*Warm*],
      [PDF raster], [`pdfium-render`], [14 ms],
      [OKLab recolor], [$64^3$ LUT], [2.1 ms],
      [`.md` live watch], [`typst`+`mitex`], [98 ms],
      [2#sym.times handoff], [PNG + OSC 52], [11 ms],
    )
  ],
  [
    #block(
      width: 100%,
      breakable: false,
      stroke: 0.5pt + rgb("#d4d4d8"),
      inset: 4.5pt,
      radius: 2pt,
      [
        #image("photo-inset.png", width: 100%, height: 86pt, fit: "cover")
        #v(0.22em)
        #text(size: 7.4pt, fill: rgb("#3f3f46"))[*Figure 2:* Masked optical raster (`area < 75%`). Excluded from OKLab transfer so photographic color stays natural.]
      ]
    )
  ]
)

#v(0.32em)
#line(length: 100%, stroke: 0.4pt + rgb("#a1a1aa"))
#v(0.18em)
#text(size: 7.4pt, fill: rgb("#3f3f46"))[
  *References* #h(0.5em) [1] A. Vaswani et al., *Attention Is All You Need*, NeurIPS 2017 (`arXiv:1706.03762`). #h(0.4em) [2] B. Ottosson, *A perceptual color space for image processing (OKLab)*, 2020.
]
