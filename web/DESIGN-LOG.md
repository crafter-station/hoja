# `hoja.crafter.run` — Design Log (`$award-site`)

Status: **v0.2.1 shipped — 5-chapter interactive showcase + SSR editorial landing, split docs, playbooks, integrations, comparison, OKLab engineering deep dive, and generated `llms.txt`**
Repo: `crafter-station/hoja` (`web/`)
Deploy target: Vercel (`crafter-station` scope) -> `hoja.crafter.run`

---

## Step 1: The One Idea

**The one sentence:**
> The site IS a live arXiv paper sitting on a terminal's dark glass, where scrolling scrubs OKLab ink transfer, reveals `;` citation link hints and multi-doc stack search, drags an equation straight into an agent pane, applies isolated agent annotations, and exports to Obsidian alongside live `--watch` authoring.

**Unique art direction sentence (anti-template anchor):**
> High-contrast New Computer Modern letterpress paper meeting `#18181b` obsidian terminal dark glass across a single continuous OKLab luminance transfer, lit like a drafting desk over dark slate, bisected by one surgical burnt-orange sigma calibration line (`#f97316`).

**Rejected candidates (4 killed with reasons):**
1. **Generic dark SaaS hero with purple gradient and 3 feature cards:** Cloneable in 5 seconds; treats a graphics-protocol terminal tool like an enterprise dashboard.
2. **Floating 3D MacBook mockup showing a static screenshot:** Decorative 3D hardware motion hides the actual perceptual rendering mechanism (`src/recolor.rs`).
3. **Plain CLI documentation / README mirror page:** Useful for reference docs, wrong fit for an `$award-site` product showcase; loses the visceral "paper becomes terminal glass" proof.
4. **Static GIF grid of terminal recordings:** Breaks object continuity between chapters (every tile is a hard cut) and fails the permanence rule.

**Archetype:**
**Object Hero** (one physical academic paper sheet studied and transformed across the entire document) fused with **Product Demo of Itself** (the WebGL2 fragment shader literally runs the exact OKLab lightness transfer, chroma gate, gamut clamp, and raster photo masking ported line-for-line from `src/recolor.rs`), backed by full SSR editorial sections below the fold for zero-JS readability, SEO, and GEO.

**5-Chapter Continuous Hero Chain (zero cuts; one sheet persists end-to-end across `800svh`, with `prefers-reduced-motion` support and instant chapter-jump chips):**
1. **Chapter 1 — Open Anything + OKLab Ink Transfer:** Full-bleed Typst-compiled `v0.2.1` specimen resting on a lit drafting desk beside immediate copyable install (`curl`/`brew`/`bun`/`cargo`) and `npx skills add crafter-station/hoja`. Scroll or drag scrubs the live GLSL OKLab optical wipe (`--t-wipe: 0 -> 1`).
2. **Chapter 2 — Citations, Auto-Crop & Control Plane:** That exact sheet auto-crops (`-25.9%` margin, vertical arXiv stamp stripped), docks into a Ghostty/Rex split pane, lights up `;` link-hint chips (`a` internal jump, `A` background arXiv fetch -> `1/2*`), and shows `hoja ctl search`, `ctl open`, and `ctl peek` beside the paper without stealing focus.
3. **Chapter 3 — Equation -> 2× Agent Handoff:** A 3px `#f97316` rubber-band box sweeps over Equation (1), lifting the crisp 2x paper-ink `region.png` crop across the divider into the coding agent pane over OSC 52.
4. **Chapter 4 — Bidirectional Study Desk:** Real prompt + valid `hoja annot apply --active - --by fx --batch study-1 < marks.json` writing into isolated `<hash>.fx.json` sidecar (solid human bars vs. dashed agent underlines and hollow `fx` badge, `k` keep, `v` hide, `100+ fps · 0.05 ms · gpu`).
5. **Chapter 5 — Obsidian Export, Live `--watch` & Install Finale:** The sheet live-compiles in place (`98 ms` `typst` + `mitex`) beside `hoja annot export --active --obsidian --include-agent` YAML frontmatter, closing on the monumental `hoja` wordmark above copyable install commands (`curl`, `brew`, `bun`, `npm`, `cargo install hoja`, `hoja setup`, `npx skills add crafter-station/hoja`, `hoja 1706.03762`, `hoja rex install`), followed directly by SSR editorial landing sections.

**Handmade Real Specimen Assets (`web/assets/specimen/`):**
- `paper-sheet.typ` -> `paper-sheet.png` (`2040x2640`, real Typst `New Computer Modern` + `New Computer Modern Math`, original Crafter Station Systems Group specimen citing Vaswani et al. [1] verbatim for Equation (1) with zero invented attribution).
- `photo-inset.png` (`560x320`, custom procedural optical dispersion prism photograph for Figure 2 photo-mask verification).
- `region-eq1.png` (`1260x210`, literal 2x pixel crop of Equation (1) from `paper-sheet.png`).
- `sample-math.typ` -> `sample-math.png` (`1467x935`, compiled directly from `fixtures/sample-math.md` using `src/compile.rs`'s exact `cmarker:0.1.10` + `mitex:0.2.7` pipeline).

**Anti-clone test (3 closest goldenset sites):**
1. **Oryzo** (`goldenset/oryzo`): Shared principle = single tactile physical object studied on a lit desk/ground across a long document. Distinct from `hoja`: cork hardware 3D splat vs flat optical paper-to-terminal shader transformation.
2. **Daylight** (`goldenset/daylight`): Shared principle = paper-surface tactile warmth + serif display voice + day-to-night tonal shift. Distinct from `hoja`: consumer sunlit tablet photography vs obsidian Ghostty/Rex developer terminal split + live OKLab math.
3. **Anime.js** (`goldenset/anime-js`): Shared principle = technical tool demonstrating its own mechanism on dark carbon studio ground with hairline grids. Distinct from `hoja`: mechanical 3D lens wireframe vs real New Computer Modern arXiv sheet and live agent handoff.

---

## Step 2: Art Direction, Tokens & Restraint Budget

- **Token file:** `web/tokens.css`
- **Type pairing:**
  - Brand wordmark (locked by `assets/logo-dark.svg`): `Geist Mono` 600, `-0.045em` tracking, paired with folded-sheet orange sigma mark.
  - Display / Analog Paper voice: `Instrument Serif` (400 regular + italic), `0.94` leading, `-0.028em` tracking.
  - Supporting body copy: `Geist` 400/500, `15px`, max `42ch` hero lead.
  - Terminal chrome & diegetic telemetry: `Geist Mono`, `11px` uppercase `+0.08em` tabular-nums.
- **Colour worlds:**
  - Ch 1: `#0b0b0e` lit drafting desk (`#1e1c22` upper-left radial glow) + `#f8f6f1` cotton paper <-> `#18181b` terminal glass.
  - Ch 2: `#0c0d10` dark terminal room (`#191b22` monitor rim backlight).
  - Ch 3: `#0a0a0d` focused obsidian with subtle `#1f1714` warm optical pool under `#f97316` rubber-band selection.
  - Ch 4: `#09090b` archival charcoal with warm `#1d1612` tungsten glow behind the `hoja` finale wordmark.
- **One easing family:** `--ease-out: cubic-bezier(0.16, 1, 0.3, 1)` and `--ease-inout: cubic-bezier(0.65, 0, 0.35, 1)` declared once in `tokens.css`. Scrubbed variables strictly namespaced `--t-wipe`, `--t-crop`, `--t-zoom`, `--t-drag`, `--t-compile`.
- **Restraint budget:**
  - Stays still: body paragraphs, corner metadata, terminal chrome borders, static code examples.
  - Moves with physics: the single paper sheet (OKLab wipe, auto-crop UV interpolation, zoom into Equation (1), 3px rubber-band sweep, 2x `region.png` lift across split divider, live `typst` compile swap).
- **2 Named Signature Moments:**
  1. **OKLab Optical Ink Wipe (Ch 1):** Scroll scrubs the live GLSL `src/recolor.rs` luminance transfer across the physical paper sheet behind a 1.5px `#f97316` beam while Figure 1's red/blue/green/orange strokes keep `ΔH = 0°` and Figure 2's prism photo stays masked.
  2. **2x Pixel Rubber-Band Agent Handoff (Ch 3):** A 3px `#f97316` selection frames Equation (1) on the dark glass sheet and lifts the real 2x paper-ink `region.png` across the split divider into `fx`, streaming exact unmangled LaTeX.

---

## Step 3: Scroll Model, Reduced Motion & Mobile Decision Tree

- **Chosen scroll model:** **Lenis over native scroll** driving one persistent sticky WebGL2/R3F stage (`~600svh` scroll document) with a single clock (`gsap.ticker` drives `lenis.raf`, `lenis.on("scroll", ScrollTrigger.update)`, `gsap.ticker.lagSmoothing(0)`). Scrub-only, 100% reversible, never hijacks wheel/trackpad/keyboard.
- **Reduced motion (`prefers-reduced-motion: reduce`):** Keep Lenis active (`respectReducedMotion: true` sets lerp to 1 while keeping ScrollTrigger sync alive). Swap continuous WebGL optical scrub / physical card flight for crisp crossfades between the 4 chapter states.
- **Mobile decision tree (`getGPUTier()` + `navigator.deviceMemory`):**
  - **Tier 3 + 8GB+:** Same live WebGL2 OKLab fragment shader capped at `DPR <= 1.5`, vertical stacked split terminal layout on `390x844` (`100svh` per chapter, `touch-action: pan-y`).
  - **Tier 2 or 4GB:** Same single-pass OKLab shader at `1K` downsampled sheet texture (`1020x1320`), no extra bloom/post passes.
  - **Tier 0-1 or iOS Low Power / No WebGL:** Pre-rendered paper + dark-glass chapter posters with pure CSS `clip-path` wipe fallback; full DOM copy and copyable CLI commands stay intact.

---

## Step 0: Stills Critique Loop (`1440x900` & `390x844`)

Goldenset benchmarks compared side-by-side each round:
- `goldenset/oryzo/contact-sheet.jpg` (Object Hero — lighting, physical ground, scale dominance, single focal point)
- `goldenset/daylight/contact-sheet.jpg` (Paper-to-dark tonal craft, serif editorial poise, breathing air)

### Loop Log

#### Round 1 — Initial Live WebGL2 OKLab Stills
- Artifacts: `web/stills/round1/{ch1..ch4}-{1440x900,390x844}.png`, `contact-desktop.png`, `contact-mobile.png`
- Viewport check: `scrollWidth === innerWidth` (`1440` and `390`) on all 4 chapters.
- Benchmarked side-by-side against `goldenset/oryzo/contact-sheet.jpg` and `goldenset/daylight/contact-sheet.jpg`.

| Chapter | Design | Usability | Creativity | Content | Single Biggest Gap |
|---|---:|---:|---:|---:|---|
| Ch 1 — Paper -> Terminal Ink | 6.5 | 7.5 | 8.0 | 8.0 | Wide `20px` orange beam spill muddies adjacent dark-side text; downsampled serif ink on dark glass reads ~30% dimmer than `assets/demo-math.png`. |
| Ch 2 — Margins -> Split Pane | 6.0 | 6.5 | 7.0 | 8.0 | Layout bug: floating `AUTO-CROP` badge overlaps the Abstract; dark-glass paper ink too dim; weak crop edge cues. |
| Ch 3 — Equation -> Handoff | 5.5 | 6.0 | 8.0 | 8.0 | Layout bug: lifted `region.png` bridge collides over `fx` code card on desktop and over statusbar/header on mobile. |
| Ch 4 — Live `.md` + Finale | 6.5 | 7.0 | 7.0 | 8.5 | `sample-math.png` too small/dim inside watch pane; mobile `cargo install` clipped at right edge; finale wordmark undersized. |

**Layout bugs fixed outside round budget before Round 2:**
- Replaced Ch 2 floating `AUTO-CROP` badge with dedicated top calibration rail + dashed inner crop edges (zero text overlap).
- Moved Ch 3 lifted `region.png` into a dedicated inline flex slot inside the `fx` stream (protruding cleanly across the 1px divider on desktop, staying cleanly in-flow on mobile).
- Fixed mobile titlebar tab wrapping (`white-space: nowrap; text-overflow: ellipsis`) and wrapped Ch 4 mobile `cargo install` command cleanly without clipping.

**Round 2 taste variable (1 systemic change):** Perceptual OKLab ink contrast (`pow(tRaw, 0.72)`, `inkL: 0.14`, chroma lightness floor on dark glass matching `assets/demo-math.png`) + surgical `1px` orange beam (`4.5px` tight scatter replacing `20px` muddy wash) + warmer drafting-lamp lighting and larger Ch 1/Ch 4 scale.

---

#### Round 2 — Optical Crispness & Zero-Overlap Split Pass
- Artifacts: `web/stills/round2/{ch1..ch4}-{1440x900,390x844}.png`, `contact-desktop.png`, `contact-mobile.png`
- Viewport check: `scrollWidth === innerWidth` (`1440` and `390`) on all 4 chapters.

| Chapter | Design | Usability | Creativity | Content | Single Biggest Gap |
|---|---:|---:|---:|---:|---|
| Ch 1 — Paper -> Terminal Ink | 7.5 | 8.0 | 8.5 | 8.5 | Larger hero font wrapped desktop headline onto 4 lines with single-word orphan `glass.`. |
| Ch 2 — Margins -> Split Pane | 8.0 | 8.5 | 7.5 | 8.5 | Last line of Abstract (`margins for split panes.`) peeks slightly at top of zoomed paper pane. |
| Ch 3 — Equation -> Handoff | 7.0 | 7.5 | 8.5 | 8.5 | Lifted `region.png` card (`margin-left: -46px`) grazes `(1)` inside the rubber-band box and has unused right-side white space inside card. |
| Ch 4 — Live `.md` + Finale | 8.0 | 8.5 | 7.5 | 8.5 | Passed all criteria cleanly; luminous `sample-math.png`, monumental `hoja` wordmark above copyable CLI stack. |

**Round 3 taste variable (1 focused typography & framing pass):** Lock Ch 1 desktop headline into a balanced 2-line poster lockup (zero orphan), raise Ch 2/3 zoom floor (`ny0 >= 0.282`) to open crisply on Section 1, and tighten Ch 3 lifted `region.png` card width (`372px`, `margin-left: -18px`) so `(1)` is 100% unobstructed and the crop fills its card cleanly.

---

#### Round 3 — Typographic Poise & Framing Polish (All Chapters >= 8.0)
- Artifacts: `web/stills/round3/{ch1..ch4}-{1440x900,390x844}.png`, `contact-desktop.png`, `contact-mobile.png`
- Viewport check: `scrollWidth === innerWidth` (`1440` and `390`) and `scrollHeight === innerHeight` (`900` and `844`) on all 4 chapters.
- Easing audit: `grep -rnE 'cubic-bezier\(|ease:\s*"' web/` matches ONLY `web/tokens.css:108-109`.

| Chapter | Design | Usability | Creativity | Content | Remaining Gap / Note |
|---|---:|---:|---:|---:|---|
| Ch 1 — Paper -> Terminal Ink | 8.5 | 8.5 | 9.0 | 8.5 | Clean 2-line display lockup, sharp 1px OKLab beam, vivid vector colors & natural masked prism photo on `#161619` glass. |
| Ch 2 — Margins -> Split Pane | 8.5 | 8.5 | 8.0 | 8.5 | Opens cleanly on Section 1; entire Figure 1 + caption crisp in dark glass; zero text overlap. |
| Ch 3 — Equation -> Handoff | 8.0 | 8.5 | 8.5 | 8.5 | `(1)` completely unobstructed; lifted 2x `region.png` bridges divider cleanly without covering any code or prose. |
| Ch 4 — Live `.md` + Finale | 8.5 | 8.5 | 8.0 | 9.0 | Live `typst + mitex` sheet pops like `assets/demo-math.png`; monumental `hoja` wordmark sits above centered copyable CLI commands. |

---

## Friction Notes (for Step 7 `award-site/FRICTION.md`)

- **[2026-11-29] hoja-web | 0 stills / asset capture | Win:** Compiling real single-page Typst (`New Computer Modern`) specimen PNGs (`paper-sheet.png` + `sample-math.png`) and slicing literal 2x `region-eq1.png` made every chapter immediately authentic with zero fake UI mockups and zero rights issues.
- **[2026-11-29] hoja-web | 2 shader | Missing:** Mipmap-downsampling thin Computer Modern serif strokes (2040px -> ~540px CSS) causes dark-mode OKLab lightness transfer to render body ink ~30% dimmer than native 2x Ghostty output unless compensated (`pow(tRaw, 0.72)` perceptual stroke lift). Worth noting in `webgl-craft.md` for typographic textures in WebGL.
- **[2026-11-29] hoja-web | 0 capture | Wrong/Platform:** `magick montage` failed on macOS Homebrew ImageMagick when no explicit font was installed (`unable to read font ''`), whereas `magick +append/-append` built clean contact sheets with zero font dependency. Worth updating `scripts/seams.sh` fallback.

---

## Adversarial Juror Review (Different Model Family)

- **Reviewer:** `juror` (`readonly`, different model family)
- **Weighted score on Round 3 stills:** `6.35 / 10` (Design 7.0, Usability 5.0, Creativity 7.5, Content 5.5) — Verdict: `REVISE STILLS FIRST`.
- **All 5 Juror Findings Resolved in the Live Scrolly-Telling Build (`web/src/`):**
  1. **P1 Shader Fidelity (`src/lib/oklab-shader.ts`):** Removed all artificial boosts (`pow(tRaw, 0.72)`, dark chroma/lightness lifts, sheen/grain on masked photos). Ported `src/recolor.rs:40-278` line-for-line including the `< 75%` page-area guard for `uPhotoRect`, and replaced hard-coded `ΔH 0.0°` with honest `"preserves hue · masks photos <75%"`.
  2. **P1 Honest Agent Handoff (`HojaExperience.tsx` Ch 3):** Explicitly shows the 3 real steps (`1 Select region -> 2 Copy path (OSC 52) -> 3 Paste into agent`) and labels the output card `"Example agent transcription"`.
  3. **P2 Accessible Controls & Mobile Parity:** Replaced clickable `div`s with semantic `<button>`/`<section>` controls (`min-height: 44px`), added early `Install` anchor button + labeled `01 / 04 ->` chapter button, visible `Copy` badges on both desktop and mobile with `aria-live="polite"` copied/failed feedback, and kept `sample-math.md` source visible beside the compiled preview in Ch 4 on both desktop and mobile.
  4. **P2 Contrast >= 4.5:1 (`tokens.css`):** Raised `--terminal-subtle` to `#9898a3` (>6.1:1 on `#18181c`) and `--terminal-muted` to `#c4c4cc`.
  5. **P2 Continuous Permanence (24-frame `seams` verified):** One persistent dual-texture WebGL2 `<canvas>` (`paper-sheet.png` + `sample-math.png`) scrubbed on a single `Lenis` + `GSAP ScrollTrigger` clock (`gsap.ticker.lagSmoothing(0)`). Verified across 24 frames at `1440x900` (`scrollWidth=1440`) and `390x844` (`scrollWidth=390`); caught and fixed Frame 17 `handoffT` reverse-fade and mobile bottom-bar spacing.

## Steps 4-6: Production Build, `$crafter-seo` Floor & Deploy

- **Stack (pinned in `web/package.json`, clean public `bun.lock`):** `next@15.5.29`, `react@19.3.1`, `lenis@1.3.29`, `gsap@3.15.1`, `@biomejs/biome@1.9.4`. First Load JS: `165 kB` (well within `<= 1 MB` budget).
- **Pure timeline tests:** `bun test` -> 5/5 passing (1034 assertions covering clamping, reversibility, chapter stops, and continuity).
- **`$crafter-seo` Stage 1 Floor (`Open Source Tool` archetype):**
  - `src/app/robots.ts` allowing all AI crawlers + sitemap pointer.
  - `src/app/sitemap.ts`, `public/llms.txt`, `public/llms-full.txt`.
  - Bespoke `1200x630` `public/og.png` rendered with live WebGL2 OKLab shader; full-bleed `src/app/icon.png` (192x192), `apple-icon.png` (180x180), `favicon.ico`.
  - Canonical `@graph` JSON-LD linking `https://crafter.run/#organization` (4-field stub), `https://www.railly.dev/#person`, `https://hoja.crafter.run/#app` (`SoftwareApplication`), and `#source` (`SoftwareSourceCode`).
