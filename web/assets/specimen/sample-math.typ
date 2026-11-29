#import "@preview/cmarker:0.1.10"
#import "@preview/mitex:0.2.7": mitex, mi

#set page(width: 440pt, height: auto, margin: 22pt, fill: rgb("#ffffff"))
#set text(font: "New Computer Modern", size: 11pt, fill: rgb("#111113"))
#set par(justify: false, leading: 0.65em)
#set table(stroke: 0.5pt + luma(140))

#cmarker.render(
  read("../../../fixtures/sample-math.md"),
  math: (src, block: false) => if block { mitex(src) } else { mi(src) },
)
