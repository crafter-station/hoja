export type ChapterId = 1 | 2 | 3 | 4;

export interface HojaSceneState {
  progress: number;
  chapter: ChapterId;
  // Chapter 1: Paper -> Terminal Ink optical wipe (1 = full paper, 0 = full dark glass)
  wipePos: number;
  beamOpacity: number;
  // Transition 1 -> 2: Sheet glides from right desk into left terminal pane
  dockT: number;
  // Chapter 2: Auto-crop + zoom from full sheet to Equation (1)
  cropT: number;
  terminalChromeOpacity: number;
  cropRailOpacity: number;
  // Chapter 3: Rubber-band selection + 2x region.png flight + honest 3-step handoff
  dragT: number;
  dimOutside: number;
  handoffT: number;
  pasteStep: 0 | 1 | 2 | 3;
  agentResponseOpacity: number;
  // Chapter 4: Terminal compacts upward, same WebGL sheet live-compiles into sample-math.md
  watchT: number;
  compileT: number;
  finaleT: number;
  // Editorial header opacities (mutually exclusive, smooth crossfades)
  ch1CopyOpacity: number;
  ch2HeadOpacity: number;
  ch3HeadOpacity: number;
}

export const CHAPTER_STOPS: Record<ChapterId, number> = {
  1: 0.0,
  2: 0.38,
  3: 0.68,
  4: 0.98,
};

export function clamp01(v: number): number {
  if (Number.isNaN(v) || v <= 0) return 0;
  if (v >= 1) return 1;
  return v;
}

export function range01(p: number, start: number, end: number): number {
  if (end <= start) return p >= end ? 1 : 0;
  return clamp01((p - start) / (end - start));
}

export function easeOutCubic(t: number): number {
  const c = clamp01(t);
  return 1 - (1 - c) ** 3;
}

export function easeInOutCubic(t: number): number {
  const c = clamp01(t);
  return c < 0.5 ? 4 * c * c * c : 1 - (-2 * c + 2) ** 3 / 2;
}

export function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t;
}

/**
 * Pure, deterministic, 100% reversible scroll-to-scene mapping.
 * Every visual object persists across chapter boundaries without hard cuts.
 */
export function evaluateTimeline(
  rawProgress: number,
  manualWipeOffset = 0,
): HojaSceneState {
  const p = clamp01(rawProgress);

  let chapter: ChapterId = 1;
  if (p >= 0.76) chapter = 4;
  else if (p >= 0.49) chapter = 3;
  else if (p >= 0.24) chapter = 2;

  // Chapter 1: Optical wipe starts mid-sheet (0.49) for a poster-ready frame 0,
  // then sweeps smoothly to -0.02 (100% dark terminal glass) as p -> 0.21.
  const wipeT = easeInOutCubic(range01(p, 0.0, 0.21));
  const manualScale = 1 - range01(p, 0.02, 0.14);
  const baseWipe = lerp(0.49 + manualWipeOffset * manualScale, -0.02, wipeT);
  const wipePos = Math.max(-0.02, Math.min(0.96, baseWipe));
  const beamOpacity = 1 - easeOutCubic(range01(p, 0.18, 0.22));

  // Transition 1 -> 2: Ch 1 hero copy recedes as the exact same sheet docks into the split terminal
  const ch1CopyOpacity = 1 - easeOutCubic(range01(p, 0.14, 0.24));
  const dockT = easeInOutCubic(range01(p, 0.18, 0.37));
  const terminalChromeOpacity = easeOutCubic(range01(p, 0.24, 0.35));

  // Chapter 2: Auto-crop strips wide margins + vertical arXiv stamp while zooming onto Eq (1)
  const cropT = easeInOutCubic(range01(p, 0.24, 0.44));
  const ch2HeadIn = easeOutCubic(range01(p, 0.27, 0.35));
  const ch2HeadOut = 1 - easeOutCubic(range01(p, 0.46, 0.52));
  const ch2HeadOpacity = ch2HeadIn * ch2HeadOut;
  const cropRailOpacity =
    easeOutCubic(range01(p, 0.3, 0.37)) *
    (1 - easeOutCubic(range01(p, 0.47, 0.53)));

  // Chapter 3: 3px rubber-band drag -> lift 2x region.png -> fly across divider -> paste -> transcription
  const ch3HeadIn = easeOutCubic(range01(p, 0.49, 0.56));
  const ch3HeadOut = 1 - easeOutCubic(range01(p, 0.72, 0.78));
  const ch3HeadOpacity = ch3HeadIn * ch3HeadOut;

  const dragIn = easeOutCubic(range01(p, 0.5, 0.58));
  const dragOut = 1 - easeOutCubic(range01(p, 0.73, 0.79));
  const dragT = dragIn * dragOut;
  const dimOutside = dragT;

  const handoffT = easeInOutCubic(range01(p, 0.57, 0.67));

  let pasteStep: 0 | 1 | 2 | 3 = 0;
  if (p >= 0.66 && p < 0.78) pasteStep = 3;
  else if (p >= 0.58 && p < 0.78) pasteStep = 2;
  else if (p >= 0.5 && p < 0.78) pasteStep = 1;

  const agentResponseOpacity =
    easeOutCubic(range01(p, 0.64, 0.71)) *
    (1 - easeOutCubic(range01(p, 0.73, 0.79)));

  // Chapter 4: Same split compacts upward; same WebGL sheet live-compiles paper -> sample-math.md
  const watchT = easeInOutCubic(range01(p, 0.72, 0.92));
  const compileT = easeInOutCubic(range01(p, 0.75, 0.91));
  const finaleT = easeOutCubic(range01(p, 0.83, 0.95));

  return {
    progress: p,
    chapter,
    wipePos,
    beamOpacity,
    dockT,
    cropT,
    terminalChromeOpacity,
    cropRailOpacity,
    dragT,
    dimOutside,
    handoffT,
    pasteStep,
    agentResponseOpacity,
    watchT,
    compileT,
    finaleT,
    ch1CopyOpacity,
    ch2HeadOpacity,
    ch3HeadOpacity,
  };
}
