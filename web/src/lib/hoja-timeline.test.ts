import { describe, expect, test } from "bun:test";
import { CHAPTER_STOPS, evaluateTimeline } from "./hoja-timeline";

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
    expect(s.ch1CopyOpacity).toBe(1);
    expect(s.terminalChromeOpacity).toBe(0);
  });

  test("is strictly reversible: same progress always produces identical state", () => {
    const samples = [0, 0.12, 0.25, 0.38, 0.55, 0.68, 0.82, 0.98, 1.0];
    for (const p of samples) {
      const forward = evaluateTimeline(p);
      const backward = evaluateTimeline(p);
      expect(backward).toEqual(forward);
    }
  });

  test("each chapter stop hits its exact signature state cleanly", () => {
    const ch2 = evaluateTimeline(CHAPTER_STOPS[2]);
    expect(ch2.chapter).toBe(2);
    expect(ch2.wipePos).toBeLessThanOrEqual(0);
    expect(ch2.dockT).toBe(1);
    expect(ch2.cropT).toBeGreaterThan(0.7);
    expect(ch2.terminalChromeOpacity).toBe(1);
    expect(ch2.ch2HeadOpacity).toBe(1);

    const ch3 = evaluateTimeline(CHAPTER_STOPS[3]);
    expect(ch3.chapter).toBe(3);
    expect(ch3.dragT).toBe(1);
    expect(ch3.handoffT).toBe(1);
    expect(ch3.pasteStep).toBe(3);
    expect(ch3.agentResponseOpacity).toBeGreaterThan(0.5);

    const ch4 = evaluateTimeline(CHAPTER_STOPS[4]);
    expect(ch4.chapter).toBe(4);
    expect(ch4.watchT).toBe(1);
    expect(ch4.compileT).toBe(1);
    expect(ch4.finaleT).toBe(1);
  });

  test("continuous numeric channels have no sudden jumps across 200 steps", () => {
    let prev = evaluateTimeline(0);
    for (let i = 1; i <= 200; i++) {
      const cur = evaluateTimeline(i / 200);
      expect(Math.abs(cur.wipePos - prev.wipePos)).toBeLessThan(0.08);
      expect(Math.abs(cur.dockT - prev.dockT)).toBeLessThan(0.08);
      expect(Math.abs(cur.cropT - prev.cropT)).toBeLessThan(0.08);
      expect(Math.abs(cur.watchT - prev.watchT)).toBeLessThan(0.08);
      expect(Math.abs(cur.compileT - prev.compileT)).toBeLessThan(0.12);
      prev = cur;
    }
  });
});
