import { describe, expect, test } from "bun:test";
import {
  CHAPTER_BOUNDARIES,
  CHAPTER_STOPS,
  type ChapterId,
  type HojaSceneState,
  evaluateTimeline,
} from "./hoja-timeline";

const HEADER_KEYS = [
  "ch1CopyOpacity",
  "ch2HeadOpacity",
  "ch3HeadOpacity",
  "ch4HeadOpacity",
  "finaleT",
] as const;

const SAMPLES = 1200;

function sampleStates(): HojaSceneState[] {
  const states: HojaSceneState[] = [];
  for (let i = 0; i <= SAMPLES; i++) states.push(evaluateTimeline(i / SAMPLES));
  return states;
}

describe("hoja-timeline permanence and reversibility", () => {
  test("clamps out-of-range and NaN inputs safely", () => {
    expect(evaluateTimeline(-0.5).progress).toBe(0);
    expect(evaluateTimeline(1.8).progress).toBe(1);
    expect(evaluateTimeline(Number.NaN).progress).toBe(0);
  });

  test("frame 0 starts in poster-ready mid-wipe Ch 1 state", () => {
    const s = evaluateTimeline(0);
    expect(s.chapter).toBe(1);
    expect(s.wipePos).toBeCloseTo(0.49, 2);
    expect(s.beamOpacity).toBe(1);
    expect(s.dockT).toBe(0);
    expect(s.cropT).toBe(0);
    expect(s.annotT).toBe(0);
    expect(s.ch1CopyOpacity).toBe(1);
    expect(s.terminalChromeOpacity).toBe(0);
    expect(s.finaleT).toBe(0);
  });

  test("is strictly reversible: forward and backward sweeps match on 1201 samples", () => {
    const forward = sampleStates();
    const backward: HojaSceneState[] = [];
    for (let i = SAMPLES; i >= 0; i--) {
      backward.push(evaluateTimeline(i / SAMPLES));
    }
    backward.reverse();
    expect(backward).toEqual(forward);
  });

  test("chapter counter covers 1 to 5 in order and never moves backwards", () => {
    const seen = new Set<ChapterId>();
    let prev = 0;
    for (const s of sampleStates()) {
      expect(s.chapter).toBeGreaterThanOrEqual(prev);
      prev = s.chapter;
      seen.add(s.chapter);
    }
    expect([...seen].sort()).toEqual([1, 2, 3, 4, 5]);
  });

  test("every chapter stop lands inside its own chapter", () => {
    const ids: ChapterId[] = [1, 2, 3, 4, 5];
    for (const id of ids) {
      const stop = CHAPTER_STOPS[id];
      const state = evaluateTimeline(stop);
      expect(state.chapter).toBe(id);
      if (id > 1) {
        const lower =
          CHAPTER_BOUNDARIES[`ch${id}` as keyof typeof CHAPTER_BOUNDARIES];
        expect(stop).toBeGreaterThan(lower);
      }
      if (id < 5) {
        const upper =
          CHAPTER_BOUNDARIES[
            `ch${(id + 1) as 2 | 3 | 4 | 5}` as keyof typeof CHAPTER_BOUNDARIES
          ];
        expect(stop).toBeLessThan(upper);
      }
    }
  });

  test("each chapter stop hits its exact signature state cleanly", () => {
    const ch1 = evaluateTimeline(CHAPTER_STOPS[1]);
    expect(ch1.wipePos).toBeCloseTo(0.49, 2);
    expect(ch1.ch1CopyOpacity).toBe(1);

    const ch2 = evaluateTimeline(CHAPTER_STOPS[2]);
    expect(ch2.wipePos).toBeLessThanOrEqual(0);
    expect(ch2.dockT).toBe(1);
    expect(ch2.cropT).toBeGreaterThan(0.7);
    expect(ch2.hintT).toBe(1);
    expect(ch2.terminalChromeOpacity).toBe(1);
    expect(ch2.ch2HeadOpacity).toBe(1);

    const ch3 = evaluateTimeline(CHAPTER_STOPS[3]);
    expect(ch3.hintT).toBe(0);
    expect(ch3.dragT).toBe(1);
    expect(ch3.handoffT).toBe(1);
    expect(ch3.pasteStep).toBe(3);
    expect(ch3.agentResponseOpacity).toBeGreaterThan(0.5);
    expect(ch3.ch3HeadOpacity).toBe(1);

    const ch4 = evaluateTimeline(CHAPTER_STOPS[4]);
    expect(ch4.annotT).toBe(1);
    expect(ch4.ch4HeadOpacity).toBe(1);
    expect(ch4.watchT).toBe(0);
    expect(ch4.compileT).toBe(0);
    expect(ch4.finaleT).toBe(0);

    const ch5 = evaluateTimeline(CHAPTER_STOPS[5]);
    expect(ch5.watchT).toBe(1);
    expect(ch5.compileT).toBe(1);
    expect(ch5.finaleT).toBe(1);
  });

  test("editorial headers and finale are mutually exclusive at every sample", () => {
    for (const s of sampleStates()) {
      const visible = HEADER_KEYS.filter((key) => s[key] > 0.01);
      expect(visible.length).toBeLessThanOrEqual(1);
    }
  });

  test("annotT is monotonic and completes before the Ch 4 stop", () => {
    let prev = 0;
    for (const s of sampleStates()) {
      expect(s.annotT).toBeGreaterThanOrEqual(prev - 1e-9);
      prev = s.annotT;
    }
    expect(evaluateTimeline(0.7).annotT).toBe(1);
    expect(evaluateTimeline(0.2).annotT).toBe(0);
  });

  test("continuous numeric channels have no sudden jumps across 400 steps", () => {
    let prev = evaluateTimeline(0);
    for (let i = 1; i <= 400; i++) {
      const cur = evaluateTimeline(i / 400);
      expect(Math.abs(cur.wipePos - prev.wipePos)).toBeLessThan(0.06);
      expect(Math.abs(cur.dockT - prev.dockT)).toBeLessThan(0.08);
      expect(Math.abs(cur.cropT - prev.cropT)).toBeLessThan(0.08);
      expect(Math.abs(cur.annotT - prev.annotT)).toBeLessThan(0.08);
      expect(Math.abs(cur.watchT - prev.watchT)).toBeLessThan(0.08);
      expect(Math.abs(cur.compileT - prev.compileT)).toBeLessThan(0.1);
      prev = cur;
    }
  });
});
