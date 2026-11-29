// Fixture for hoja: five pages covering dark cover, links, plain text,
// 16:9 chromatic slide, math, and a mid-gray page.
#set document(title: "Hoja Any-PDF Fixture")

// 1. Full-bleed dark cover.
#set page(paper: "a4", margin: 0pt, fill: rgb("#18181b"))
#align(center + horizon)[
  #text(fill: white, size: 30pt, weight: "bold")[Hoja Fixture]
  #v(10pt)
  #text(fill: rgb("#cbd5e1"), size: 14pt)[full-bleed dark cover]
]

#pagebreak()

// 2. Light portrait text page with safe and unsafe URI text.
#set page(paper: "a4", margin: 2.2cm, fill: white)
#set text(fill: rgb("#111111"), size: 11pt)
= Light Text Page

Clickable links:

- Web: #link("https://example.com")[https://example.com]
- Mail: #link("mailto:test@example.com")[test\@example.com]

Unsafe schemes that must never open:

- `javascript:alert(1)`
- `file:///etc/passwd`

#lorem(70)

#pagebreak()

// 3. 16:9 chromatically blue slide.
#set page(paper: "presentation-16-9", margin: 1.5cm, fill: rgb("#2050a0"))
#set text(fill: white, size: 22pt)
#align(center + horizon)[Chromatic 16:9 Slide]

#pagebreak()

// 4. A4 light text page with math.
#set page(paper: "a4", margin: 2.2cm, fill: white)
#set text(fill: rgb("#111111"), size: 11pt)
= Math Page

$ E = m c^2 $

#lorem(60)

#pagebreak()

// 5. Mid-gray page with dark text.
#set page(paper: "a4", margin: 2.2cm, fill: rgb("#888888"))
#set text(fill: rgb("#111111"), size: 11pt)
= Mid-Gray Page

#lorem(60)
