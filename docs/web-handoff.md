# Handoff: `hoja.crafter.run` (`$award-site` run)

## 1. Current state of `hoja`

- **Repo:** `/Users/raillyhugo/Programming/crafter-station/hoja` (`https://github.com/crafter-station/hoja`)
- **License:** MIT
- **Status:** `v0.1.0` shipped on `main` (V1-V6 complete, Rex Lua plugin installed, smooth scroll coalescing, 15/15 Rust tests passing, 0 warnings).
- **Existing brand & real assets in repo:**
  - `assets/logo-dark.svg` / `assets/logo-light.svg` (folded paper sheet + orange math sigma accent + monospace `hoja` wordmark)
  - `assets/demo-math.png` (real Ghostty render of `fixtures/sample-math.md`)
  - `assets/rex-palette.png` (real Rex `Cmd+Shift+P` palette with 4 Hoja actions)
  - `fixtures/sample-math.md` (live Markdown+LaTeX fixture)
  - `src/recolor.rs` (exact OKLab lightness transfer + chroma preservation math to port directly into the WebGL fragment shader)

## 2. Goal for the next session

Design and build **`hoja.crafter.run`** using the **`$award-site`** skill (`/Users/raillyhugo/kai/.claude/skills/award-site/SKILL.md`), deployed to Vercel under the **`crafter-station`** scope (never `vercel-labs`).

Recommended location: `/Users/raillyhugo/Programming/crafter-station/hoja/web` (keeps site in sync with CLI assets and docs).

## 3. Step 1 concept (already agreed)

**The one sentence:**
> The site IS a live arXiv paper sitting on a terminal's dark glass, where scrolling scrubs OKLab ink transfer, crops margins, drags an equation straight into an agent pane, and live-compiles LaTeX.

**Rejected candidates (log in `DESIGN-LOG.md`):**
1. Generic dark SaaS hero with gradient and 3 feature cards (cloneable in 5s).
2. Floating 3D MacBook mockup showing a static screenshot (decorative motion, hides mechanism).
3. Plain CLI docs page (wrong fit for `$award-site`).
4. Static GIF grid (breaks continuity between chapters).

**4-chapter continuous hero chain (one paper sheet persists through the whole scroll):**
1. **Chapter 1: Paper -> Terminal Ink**
   - Full-bleed white LaTeX paper (page 1 of *Attention Is All You Need* or original `hoja` specimen sheet).
   - Scroll scrubs a real **GLSL OKLab fragment shader** (matching `src/recolor.rs`): white paper maps to terminal dark glass (`#18181b`), black ink maps to crisp `#f4f4f5`, while colored diagrams preserve their exact hue and raster photos stay masked.
2. **Chapter 2: Margins -> Split Pane**
   - The same sheet auto-crops its white margins (stripping the left `arXiv:` margin stamp) and locks into a Rex/Ghostty split pane beside a coding agent terminal.
   - Scroll zooms smoothly into Equation 1 (`Attention(Q, K, V)`).
3. **Chapter 3: Equation -> Agent Handoff**
   - A 3px pixel rubber-band selection sweeps over Equation 1 on that exact sheet, lifting the crisp 2x `region.png` crop across the split divider into the agent pane, which emits exact `\operatorname{Attention}(Q, K, V)`.
4. **Chapter 4: Live `.md` / `.tex` + Install**
   - The sheet transitions to a live Markdown+LaTeX note compiling in ~98ms, closing cleanly on copyable commands (`cargo install --git https://github.com/crafter-station/hoja`, `hoja setup`, `hoja 1706.03762`, `hoja rex install`) and links to GitHub + Crafter Station.

## 4. Stack and guardrails

- **Runtime & tooling:** Bun (never npm), Biome (never ESLint/Prettier).
- **Web stack:** Next.js App Router, React 19, Tailwind CSS, single root WebGL/R3F canvas (survives route changes), Lenis smooth scroll, GSAP ScrollTrigger.
- **Deploy:** Vercel (`crafter-station` scope) -> `hoja.crafter.run`.
- **`$award-site` loop rules:**
  - Maintain `web/DESIGN-LOG.md` as a first-class deliverable.
  - Capture stills at `1440x900` and `390x844` with `AGENT_BROWSER_NAMESPACE=hoja-web` set.
  - Compare against 2 goldenset contact sheets per chapter; score Design/Usability/Creativity/Content >= 7 (max 3 rounds before escalating).
  - Verify transitions with `scripts/seams.sh` (24 frames, permanence rule) and record signature moments with `scripts/cast.mjs` + `scripts/measure.mjs` (60 fps, CPU 4x).
  - Run adversarial juror review on a different model family before final polish.

## 5. Exact first 3 steps for the next session

1. Read `/Users/raillyhugo/kai/.claude/skills/award-site/SKILL.md` plus `references/storytelling.md`, `references/taste.md`, and `references/scroll-models.md`.
2. Create `/Users/raillyhugo/Programming/crafter-station/hoja/web/DESIGN-LOG.md` and `tokens.css` (type pairing, OKLab terminal dark glass palette, motion tokens, restraint budget).
3. Produce Chapter 1-4 stills (static HTML + live GLSL OKLab shader first) at `1440x900` and `390x844` via isolated `agent-browser`, score them against goldenset, and iterate until every chapter scores >= 7 before scaffolding the full Next.js + Lenis + GSAP app.
