export type ChapterId = 1 | 2 | 3 | 4 | 5;

export interface HojaSceneState {
  progress: number;
  chapter: ChapterId;
  // Chapter 1: Paper -> Terminal Ink optical wipe (1 = full paper, 0 = full dark glass)
  wipePos: number;
  beamOpacity: number;
  // Transition 1 -> 2: Sheet glides from right desk into left terminal pane
  dockT: number;
  // Chapter 2: Auto-crop + zoom + live ; link-hint chips
  cropT: number;
  hintT: number;
  terminalChromeOpacity: number;
  cropRailOpacity: number;
  // Chapter 3: Rubber-band selection + 2x region.png flight + honest 3-step handoff
  dragT: number;
  dimOutside: number;
  handoffT: number;
  pasteStep: 0 | 1 | 2 | 3;
  agentResponseOpacity: number;
  // Chapter 4: Bidirectional annotations (solid human bars, dashed agent marks, sidecars)
  annotT: number;
  // Chapter 5: Terminal compacts upward, same WebGL sheet live-compiles into sample-math.md
  watchT: number;
  compileT: number;
  finaleT: number;
  // Editorial header opacities (mutually exclusive, smooth crossfades)
  ch1CopyOpacity: number;
  ch2HeadOpacity: number;
  ch3HeadOpacity: number;
  ch4HeadOpacity: number;
}

export const CHAPTER_STOPS: Record<ChapterId, number> = {
  1: 0.0,
  2: 0.28,
  3: 0.5,
  4: 0.72,
  5: 0.98,
};

/**
 * Scroll positions where the chapter counter flips. Each value sits in the gap
 * between two editorial headers so every CHAPTER_STOPS entry lands squarely
 * inside its own chapter with no overlapping copy.
 */
export const CHAPTER_BOUNDARIES = {
  ch2: 0.2,
  ch3: 0.42,
  ch4: 0.61,
  ch5: 0.82,
} as const;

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
  if (p >= CHAPTER_BOUNDARIES.ch5) chapter = 5;
  else if (p >= CHAPTER_BOUNDARIES.ch4) chapter = 4;
  else if (p >= CHAPTER_BOUNDARIES.ch3) chapter = 3;
  else if (p >= CHAPTER_BOUNDARIES.ch2) chapter = 2;

  // Chapter 1: Optical wipe starts mid-sheet (0.49) for a poster-ready frame 0,
  // then sweeps smoothly to -0.02 (100% dark terminal glass) as p -> 0.15.
  const wipeT = easeInOutCubic(range01(p, 0.0, 0.15));
  const manualScale = 1 - range01(p, 0.02, 0.1);
  const baseWipe = lerp(0.49 + manualWipeOffset * manualScale, -0.02, wipeT);
  const wipePos = Math.max(-0.02, Math.min(0.96, baseWipe));
  const beamOpacity = 1 - easeOutCubic(range01(p, 0.12, 0.16));

  // Transition 1 -> 2: Ch 1 hero copy recedes as the exact same sheet docks into the split terminal
  const ch1CopyOpacity = 1 - easeOutCubic(range01(p, 0.09, 0.15));
  const dockT = easeInOutCubic(range01(p, 0.12, 0.26));
  const terminalChromeOpacity = easeOutCubic(range01(p, 0.16, 0.23));

  // Chapter 2: Auto-crop strips wide margins + vertical arXiv stamp while ; link hints light up
  const cropT = easeInOutCubic(range01(p, 0.18, 0.3));
  const hintT =
    easeOutCubic(range01(p, 0.22, 0.27)) *
    (1 - easeOutCubic(range01(p, 0.34, 0.39)));
  const ch2HeadIn = easeOutCubic(range01(p, 0.19, 0.25));
  const ch2HeadOut = 1 - easeOutCubic(range01(p, 0.33, 0.38));
  const ch2HeadOpacity = ch2HeadIn * ch2HeadOut;
  const cropRailOpacity =
    easeOutCubic(range01(p, 0.22, 0.27)) *
    (1 - easeOutCubic(range01(p, 0.33, 0.38)));

  // Chapter 3: 3px rubber-band drag -> lift 2x region.png -> fly across divider -> paste -> transcription
  const ch3HeadIn = easeOutCubic(range01(p, 0.405, 0.465));
  const ch3HeadOut = 1 - easeOutCubic(range01(p, 0.52, 0.57));
  const ch3HeadOpacity = ch3HeadIn * ch3HeadOut;

  const dragIn = easeOutCubic(range01(p, 0.35, 0.41));
  const dragOut = 1 - easeOutCubic(range01(p, 0.53, 0.58));
  const dragT = dragIn * dragOut;
  const dimOutside = dragT;

  const handoffT = easeInOutCubic(range01(p, 0.41, 0.48));

  let pasteStep: 0 | 1 | 2 | 3 = 0;
  if (p >= 0.49 && p < 0.58) pasteStep = 3;
  else if (p >= 0.42 && p < 0.58) pasteStep = 2;
  else if (p >= 0.35 && p < 0.58) pasteStep = 1;

  const agentResponseOpacity =
    easeOutCubic(range01(p, 0.45, 0.5)) *
    (1 - easeOutCubic(range01(p, 0.53, 0.58)));

  // Chapter 4: Bidirectional annotate. Human marks stay solid, agent marks arrive
  // dashed with hollow badges through isolated sidecars.
  const annotT = easeInOutCubic(range01(p, 0.56, 0.66));

  const ch4HeadIn = easeOutCubic(range01(p, 0.61, 0.67));
  const ch4HeadOut = 1 - easeOutCubic(range01(p, 0.76, 0.81));
  const ch4HeadOpacity = ch4HeadIn * ch4HeadOut;

  // Chapter 5: Same split compacts upward; same WebGL sheet live-compiles paper -> sample-math.md
  const watchT = easeInOutCubic(range01(p, 0.79, 0.92));
  const compileT = easeInOutCubic(range01(p, 0.83, 0.93));
  const finaleT = easeOutCubic(range01(p, 0.86, 0.95));

  return {
    progress: p,
    chapter,
    wipePos,
    beamOpacity,
    dockT,
    cropT,
    hintT,
    terminalChromeOpacity,
    cropRailOpacity,
    dragT,
    dimOutside,
    handoffT,
    pasteStep,
    agentResponseOpacity,
    annotT,
    watchT,
    compileT,
    finaleT,
    ch1CopyOpacity,
    ch2HeadOpacity,
    ch3HeadOpacity,
    ch4HeadOpacity,
  };
}
