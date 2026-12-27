"use client";

import {
  CHAPTER_STOPS,
  type ChapterId,
  clamp01,
  easeOutCubic,
  evaluateTimeline,
  lerp,
  range01,
} from "@/lib/hoja-timeline";
import { OklabDualRenderer, PAPER_METRICS } from "@/lib/oklab-shader";
import {
  AGENT_SKILL_INSTALL_CMD,
  INSTALL_CHANNELS,
  type InstallChannelId,
} from "@/lib/site-commands";
import {
  CH1_TELEMETRY,
  FINALE_SUB,
  HERO_H1,
  HERO_LEAD,
  VERSION,
} from "@/lib/site-copy";
import gsap from "gsap";
import { ScrollTrigger } from "gsap/ScrollTrigger";
import Lenis from "lenis";
import { useCallback, useEffect, useRef, useState } from "react";
import { HojaMark } from "./HojaMark";
import { SiteHeader } from "./SiteHeader";
import { THEME_EVENT } from "./ThemeToggle";

interface BoxRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

interface MeasuredLayout {
  isMobile: boolean;
  heroRect: BoxRect;
  termFullRect: BoxRect;
  termCompactRect: BoxRect;
  splitPaperRect: BoxRect;
  watchPaperRect: BoxRect;
  dropSlotOffset: { left: number; top: number; width: number };
}

interface InstallCommand {
  id: string;
  cmd: string;
  note: string;
  render: React.ReactNode;
}

function renderInstallChannel(id: InstallChannelId): React.ReactNode {
  switch (id) {
    case "curl":
      return (
        <>
          curl <span className="syn-o">-fsSL</span>{" "}
          <span className="syn-f">https://hoja.crafter.run/install.sh</span> |
          sh
        </>
      );
    case "brew":
      return (
        <>
          brew <span className="syn-s">install</span>{" "}
          <span className="syn-f">crafter-station/tap/hoja</span>
        </>
      );
    case "bun":
      return (
        <>
          bun <span className="syn-s">add</span>{" "}
          <span className="syn-o">-g</span>{" "}
          <span className="syn-f">@crafter/hoja</span>
        </>
      );
    case "npm":
      return (
        <>
          npm <span className="syn-s">install</span>{" "}
          <span className="syn-o">-g</span>{" "}
          <span className="syn-f">@crafter/hoja</span>
        </>
      );
    case "cargo":
      return (
        <>
          cargo <span className="syn-s">install</span>{" "}
          <span className="syn-f">hoja</span>
        </>
      );
  }
}

const POST_INSTALL_COMMANDS: InstallCommand[] = [
  {
    id: "setup",
    cmd: "hoja setup",
    note: "SHA-256 verified libpdfium",
    render: (
      <>
        hoja <span className="syn-s">setup</span>
      </>
    ),
  },
  {
    id: "skills",
    cmd: AGENT_SKILL_INSTALL_CMD,
    note: "Claude Code · Codex · fx",
    render: (
      <>
        npx <span className="syn-s">skills add</span>{" "}
        <span className="syn-f">crafter-station/hoja</span>
      </>
    ),
  },
  {
    id: "document",
    cmd: "hoja 1706.03762",
    note: "PDF · URL · arXiv · EPUB · .typ",
    render: (
      <>
        hoja <span className="syn-f">1706.03762</span>
      </>
    ),
  },
  {
    id: "rex",
    cmd: "hoja rex install",
    note: "Cmd+Shift+P palette",
    render: (
      <>
        hoja <span className="syn-s">rex install</span>
      </>
    ),
  },
];

const CHAPTER_JUMPS: readonly { id: ChapterId; label: string }[] = [
  { id: 1, label: "01 open" },
  { id: 2, label: "02 ; cite" },
  { id: 3, label: "03 snip" },
  { id: 4, label: "04 annotate" },
  { id: 5, label: "05 export" },
];

const CHAPTER_WORLD: Record<
  ChapterId,
  {
    bg: string;
    glow: string;
    lightBg: string;
    lightGlow: string;
    telemetry: string;
    hint: string;
  }
> = {
  1: {
    bg: "#0b0b0e",
    glow: "#1e1c22",
    lightBg: "#f6f5f0",
    lightGlow: "#e9e5da",
    telemetry: CH1_TELEMETRY,
    hint: "Scroll to scrub ↓",
  },
  2: {
    bg: "#0c0d10",
    glow: "#191b22",
    lightBg: "#f5f4ef",
    lightGlow: "#e7e7dd",
    telemetry: "; link hints · stack 1/2* · hoja ctl search",
    hint: "02 · Citations & Stack ↓",
  },
  3: {
    bg: "#0a0a0d",
    glow: "#1f1714",
    lightBg: "#f7f4ee",
    lightGlow: "#eee2d3",
    telemetry: "Handoff · 2× region.png · OSC 52 clipboard path",
    hint: "03 · Equation → Agent ↓",
  },
  4: {
    bg: "#0a0b0e",
    glow: "#1c1522",
    lightBg: "#f6f3ee",
    lightGlow: "#eee3e3",
    telemetry: "Bidirectional · solid human · dashed agent · 0.05 ms",
    hint: "04 · Agent <-> Reader ↓",
  },
  5: {
    bg: "#09090b",
    glow: "#1d1612",
    lightBg: "#f7f5f0",
    lightGlow: "#f0e5d8",
    telemetry: "--obsidian export · typst + mitex · --watch",
    hint: "hoja.crafter.run",
  },
};

function lerpRect(a: BoxRect, b: BoxRect, t: number): BoxRect {
  return {
    left: lerp(a.left, b.left, t),
    top: lerp(a.top, b.top, t),
    width: lerp(a.width, b.width, t),
    height: lerp(a.height, b.height, t),
  };
}

function paperPaneInsideTerminal(term: BoxRect, isMobile: boolean): BoxRect {
  const titlebarH = 34;
  const statusH = 28;
  const bodyTop = term.top + titlebarH;
  const bodyH = Math.max(80, term.height - titlebarH);
  if (isMobile) {
    const paneH = Math.max(60, (bodyH - 1) * 0.5 - statusH);
    return {
      left: term.left + 1,
      top: bodyTop,
      width: Math.max(80, term.width - 2),
      height: paneH,
    };
  }
  const leftW = Math.max(120, (term.width - 3) * (1.24 / (1.24 + 0.96)));
  return {
    left: term.left + 1,
    top: bodyTop,
    width: leftW,
    height: Math.max(80, bodyH - statusH),
  };
}

function computeAspectNoteWindow(
  paneWidth: number,
  paneHeight: number,
): [number, number, number, number] {
  const paneAspect = Math.max(0.2, paneWidth / Math.max(1, paneHeight));
  const noteAspect = PAPER_METRICS.noteAspect;
  if (paneAspect >= noteAspect) {
    // Pane is wider than sample-math.png: fit vertically with crisp margin
    const fitH = 0.94;
    const fitW = (fitH * paneAspect) / noteAspect;
    const padX = (fitW - 0.94) * 0.5;
    return [0.03 - padX, 0.03, 0.97 + padX, 0.97];
  }
  // Pane is taller: fit width cleanly
  const fitW = 0.94;
  const fitH = (fitW * noteAspect) / paneAspect;
  const padY = (fitH - 0.94) * 0.5;
  return [0.03, 0.03 - padY, 0.97, 0.97 + padY];
}

// Ch 2 live ; link-hint chip anchors in paper UV (spaced cleanly over citation line)
const HINT_CITE_ANCHOR = { x: 0.435, y: 0.296 };
const HINT_BG_ANCHOR = { x: 0.615, y: 0.296 };

// Ch 4 bidirectional annotation geometry in paper UV (top-left origin),
// snapped to the paragraph above Equation (1) and to Equation (1) itself.
const ANNOT_HUMAN_RECT = { x: 0.134, y: 0.2995, w: 0.568, h: 0.0155 };
const ANNOT_AGENT_RECT = { x: 0.322, y: 0.4045, w: 0.368, h: 0 };
const ANNOT_BADGE_ANCHOR = { x: 0.704, y: 0.376 };

export function HojaExperience() {
  const journeyRef = useRef<HTMLDivElement | null>(null);
  const stickyRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const sheetBoxRef = useRef<HTMLDivElement | null>(null);
  const paperRimRef = useRef<HTMLDivElement | null>(null);
  const vernierTopRef = useRef<HTMLDivElement | null>(null);
  const vernierBottomRef = useRef<HTMLDivElement | null>(null);
  const railFillRef = useRef<HTMLDivElement | null>(null);

  const heroAnchorRef = useRef<HTMLDivElement | null>(null);
  const measureSplitRef = useRef<HTMLDivElement | null>(null);
  const measureWatchRef = useRef<HTMLDivElement | null>(null);

  const ch1CopyRef = useRef<HTMLDivElement | null>(null);
  const ch2HeadRef = useRef<HTMLDivElement | null>(null);
  const ch3HeadRef = useRef<HTMLDivElement | null>(null);
  const ch4HeadRef = useRef<HTMLDivElement | null>(null);

  const terminalRef = useRef<HTMLElement | null>(null);
  const cropRailRef = useRef<HTMLDivElement | null>(null);
  const paneCh2Ref = useRef<HTMLDivElement | null>(null);
  const paneCh3Ref = useRef<HTMLDivElement | null>(null);
  const paneCh4Ref = useRef<HTMLDivElement | null>(null);
  const paneWatchRef = useRef<HTMLDivElement | null>(null);
  const dropSlotRef = useRef<HTMLDivElement | null>(null);
  const agentRespRef = useRef<HTMLDivElement | null>(null);
  const rubberBandRef = useRef<HTMLDivElement | null>(null);
  const flyingCardRef = useRef<HTMLDivElement | null>(null);
  const finaleRef = useRef<HTMLDivElement | null>(null);
  const hintLayerRef = useRef<HTMLDivElement | null>(null);
  const hintSkyRef = useRef<HTMLDivElement | null>(null);
  const hintMintRef = useRef<HTMLDivElement | null>(null);
  const annotLayerRef = useRef<HTMLDivElement | null>(null);
  const annotHumanRef = useRef<HTMLDivElement | null>(null);
  const annotHumanFillRef = useRef<HTMLSpanElement | null>(null);
  const annotAgentRef = useRef<HTMLDivElement | null>(null);
  const annotBadgeRef = useRef<HTMLDivElement | null>(null);

  const rendererRef = useRef<OklabDualRenderer | null>(null);
  const layoutRef = useRef<MeasuredLayout | null>(null);
  const lenisRef = useRef<Lenis | null>(null);
  const reducedMotionRef = useRef(false);
  const progressRef = useRef(0);
  const manualWipeOffsetRef = useRef(0);
  const draggingWipeRef = useRef(false);
  const lastChapterRef = useRef<ChapterId>(1);
  const lastPasteStepRef = useRef<0 | 1 | 2 | 3>(0);

  const [chapter, setChapter] = useState<ChapterId>(1);
  const [pasteStep, setPasteStep] = useState<0 | 1 | 2 | 3>(0);
  const [installChannel, setInstallChannel] =
    useState<InstallChannelId>("curl");
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [copyStatus, setCopyStatus] = useState<string>("");
  const [webglFallback, setWebglFallback] = useState(false);

  const measureLayout = useCallback((): MeasuredLayout | null => {
    const sticky = stickyRef.current;
    const hero = heroAnchorRef.current;
    const splitW = measureSplitRef.current;
    const watchW = measureWatchRef.current;
    if (!sticky || !hero || !splitW || !watchW) return null;

    const sRect = sticky.getBoundingClientRect();
    const toLocal = (el: HTMLElement): BoxRect => {
      const r = el.getBoundingClientRect();
      return {
        left: r.left - sRect.left,
        top: r.top - sRect.top,
        width: r.width,
        height: r.height,
      };
    };

    const isMobile = window.innerWidth <= 820;
    const heroRect = toLocal(hero);
    const termFullRect = toLocal(splitW);
    const termCompactRect = toLocal(watchW);
    const splitPaperRect = paperPaneInsideTerminal(termFullRect, isMobile);
    const watchPaperRect = paperPaneInsideTerminal(termCompactRect, isMobile);

    // Measure drop slot inside right pane relative to full terminal rect
    const titlebarH = 34;
    const rightLeft = isMobile
      ? termFullRect.left + 12
      : termFullRect.left + splitPaperRect.width + 18;
    const rightTop = isMobile
      ? termFullRect.top +
        titlebarH +
        (termFullRect.height - titlebarH) * 0.5 +
        88
      : termFullRect.top + titlebarH + 132;
    const rightWidth = isMobile
      ? Math.max(180, termFullRect.width - 24)
      : Math.min(
          365,
          Math.max(220, termFullRect.width - splitPaperRect.width - 36),
        );

    const measured: MeasuredLayout = {
      isMobile,
      heroRect,
      termFullRect,
      termCompactRect,
      splitPaperRect,
      watchPaperRect,
      dropSlotOffset: { left: rightLeft, top: rightTop, width: rightWidth },
    };
    layoutRef.current = measured;
    return measured;
  }, []);

  const applyChapterPalette = useCallback((id: ChapterId) => {
    const root = document.documentElement;
    const world = CHAPTER_WORLD[id];
    const light = root.dataset.theme === "light";
    root.style.setProperty("--bg", light ? world.lightBg : world.bg);
    root.style.setProperty("--desk-glow", light ? world.lightGlow : world.glow);
  }, []);

  const applyProgress = useCallback(
    (rawP: number) => {
      progressRef.current = rawP;
      const layout = layoutRef.current;
      if (!layout) return;

      const s = evaluateTimeline(rawP, manualWipeOffsetRef.current);

      if (s.chapter !== lastChapterRef.current) {
        lastChapterRef.current = s.chapter;
        setChapter(s.chapter);
        applyChapterPalette(s.chapter);
      }

      if (s.pasteStep !== lastPasteStepRef.current) {
        lastPasteStepRef.current = s.pasteStep;
        setPasteStep(s.pasteStep);
      }

      if (railFillRef.current) {
        railFillRef.current.style.transform = `scaleX(${s.progress})`;
      }

      // 1. Editorial headers (mutually exclusive)
      if (ch1CopyRef.current) {
        ch1CopyRef.current.style.opacity = String(s.ch1CopyOpacity);
        ch1CopyRef.current.style.transform = `translate3d(0, ${-22 * (1 - s.ch1CopyOpacity)}px, 0)`;
        ch1CopyRef.current.style.pointerEvents =
          s.ch1CopyOpacity > 0.2 ? "auto" : "none";
      }
      if (ch2HeadRef.current) {
        ch2HeadRef.current.style.opacity = String(s.ch2HeadOpacity);
        ch2HeadRef.current.style.transform = `translate3d(0, ${14 * (1 - s.ch2HeadOpacity)}px, 0)`;
      }
      if (ch3HeadRef.current) {
        ch3HeadRef.current.style.opacity = String(s.ch3HeadOpacity);
        ch3HeadRef.current.style.transform = `translate3d(0, ${14 * (1 - s.ch3HeadOpacity)}px, 0)`;
      }
      if (ch4HeadRef.current) {
        ch4HeadRef.current.style.opacity = String(s.ch4HeadOpacity);
        ch4HeadRef.current.style.transform = `translate3d(0, ${14 * (1 - s.ch4HeadOpacity)}px, 0)`;
      }

      // 2. Shared Ghostty split terminal (Ch 2 -> Ch 3 -> Ch 4 -> Ch 5 compact)
      const termRect = lerpRect(
        layout.termFullRect,
        layout.termCompactRect,
        s.watchT,
      );
      if (terminalRef.current) {
        terminalRef.current.style.opacity = String(s.terminalChromeOpacity);
        terminalRef.current.style.left = `${termRect.left}px`;
        terminalRef.current.style.top = `${termRect.top}px`;
        terminalRef.current.style.width = `${termRect.width}px`;
        terminalRef.current.style.height = `${termRect.height}px`;
      }
      if (cropRailRef.current) {
        cropRailRef.current.style.opacity = String(s.cropRailOpacity);
      }

      // Right pane crossfades cleanly between Ch 2 (idle fx), Ch 3 (3-step handoff),
      // Ch 4 (annot CLI) and Ch 5 (sample-math.md live buffer)
      const ch3Mix = range01(s.progress, 0.36, 0.41);
      const annotMix = range01(s.progress, 0.58, 0.64);
      const watchMix = range01(s.progress, 0.79, 0.85);
      if (paneCh2Ref.current) {
        paneCh2Ref.current.style.opacity = String(
          (1 - ch3Mix) * (1 - annotMix) * (1 - watchMix),
        );
      }
      if (paneCh3Ref.current) {
        paneCh3Ref.current.style.opacity = String(
          ch3Mix * (1 - annotMix) * (1 - watchMix),
        );
      }
      if (paneCh4Ref.current) {
        paneCh4Ref.current.style.opacity = String(annotMix * (1 - watchMix));
      }
      if (paneWatchRef.current) {
        paneWatchRef.current.style.opacity = String(watchMix);
      }
      if (agentRespRef.current) {
        agentRespRef.current.style.opacity = String(s.agentResponseOpacity);
        agentRespRef.current.style.transform = `translate3d(0, ${10 * (1 - s.agentResponseOpacity)}px, 0)`;
      }

      // 3. THE SINGLE PERSISTENT WEBGL2 SHEET BOX (Ch 1 desk -> Ch 2/3 split pane -> Ch 4 live watch pane)
      const rect12 = lerpRect(layout.heroRect, layout.splitPaperRect, s.dockT);
      const liveSheetRect = lerpRect(rect12, layout.watchPaperRect, s.watchT);

      if (sheetBoxRef.current) {
        sheetBoxRef.current.style.left = `${liveSheetRect.left}px`;
        sheetBoxRef.current.style.top = `${liveSheetRect.top}px`;
        sheetBoxRef.current.style.width = `${liveSheetRect.width}px`;
        sheetBoxRef.current.style.height = `${liveSheetRect.height}px`;
        const radius = lerp(3, 0, s.dockT);
        sheetBoxRef.current.style.borderRadius = `${radius}px`;
        sheetBoxRef.current.style.boxShadow =
          s.dockT < 0.85
            ? `0 20px 48px rgba(0,0,0,${(0.56 * (1 - s.dockT)).toFixed(3)})`
            : "none";
        sheetBoxRef.current.style.cursor =
          s.progress < 0.1 ? "ew-resize" : "default";
      }

      if (paperRimRef.current) {
        paperRimRef.current.style.boxShadow =
          s.dockT < 0.85
            ? `inset 0 1px 0 rgba(255,255,255,${(0.22 * (1 - s.dockT)).toFixed(3)}), inset 0 0 0 1px rgba(244,244,245,${(0.14 * (1 - s.dockT)).toFixed(3)})`
            : "none";
      }

      // Ch 1 optical wipe vernier labels
      const vernierOpacity = s.beamOpacity * (1 - s.dockT);
      if (vernierTopRef.current) {
        vernierTopRef.current.style.opacity = String(vernierOpacity);
        vernierTopRef.current.style.left = `${Math.max(12, Math.min(88, s.wipePos * 100))}%`;
      }
      if (vernierBottomRef.current) {
        vernierBottomRef.current.style.opacity = String(vernierOpacity);
        vernierBottomRef.current.style.left = `${Math.max(18, Math.min(82, s.wipePos * 100))}%`;
      }

      // 4. Exact aspect-ratio-preserving UV window for the live WebGL2 shader
      const liveAspect = Math.max(
        0.2,
        liveSheetRect.width / Math.max(1, liveSheetRect.height),
      );
      const x0 = lerp(0.0, PAPER_METRICS.cropWindow[0], s.cropT);
      const x1 = lerp(1.0, PAPER_METRICS.cropWindow[2], s.cropT);
      const winW = x1 - x0;
      const winH = Math.min(1.0, (winW * PAPER_METRICS.aspect) / liveAspect);
      const eqCenterY = 0.378;
      const zoomedY0 = Math.max(
        0.278,
        Math.min(eqCenterY - winH * 0.25, 1.0 - winH),
      );
      const y0 = lerp(0.0, zoomedY0, s.cropT);
      const y1 = y0 + winH;
      const paperWindow: [number, number, number, number] = [x0, y0, x1, y1];
      const noteWindow = computeAspectNoteWindow(
        liveSheetRect.width,
        liveSheetRect.height,
      );

      const renderer = rendererRef.current;
      if (renderer) {
        renderer.state.wipePos = s.wipePos;
        renderer.state.beamOpacity = s.beamOpacity;
        renderer.state.paperWindow = paperWindow;
        renderer.state.noteWindow = noteWindow;
        renderer.state.dimOutside = s.dimOutside;
        renderer.state.compileT = s.compileT;
        renderer.render();
      }

      // 5. Ch 2 live ; link hints + Ch 4 bidirectional annotation marks, pixel-aligned on paper UV
      const annotFade = 1 - easeOutCubic(range01(s.progress, 0.74, 0.8));
      const annotAlpha = clamp01(s.annotT * annotFade);
      const humanSweep = easeOutCubic(range01(s.annotT, 0.0, 0.55));
      const agentSweep = easeOutCubic(range01(s.annotT, 0.32, 1.0));
      const badgeT = clamp01(range01(s.annotT, 0.42, 0.82));
      const winX = Math.max(0.001, x1 - x0);
      const winY = Math.max(0.001, y1 - y0);

      if (hintLayerRef.current) {
        hintLayerRef.current.style.opacity = String(s.hintT);
      }
      if (hintSkyRef.current) {
        hintSkyRef.current.style.left = `${((HINT_CITE_ANCHOR.x - x0) / winX) * 100}%`;
        hintSkyRef.current.style.top = `${((HINT_CITE_ANCHOR.y - y0) / winY) * 100}%`;
      }
      if (hintMintRef.current) {
        hintMintRef.current.style.left = `${((HINT_BG_ANCHOR.x - x0) / winX) * 100}%`;
        hintMintRef.current.style.top = `${((HINT_BG_ANCHOR.y - y0) / winY) * 100}%`;
      }

      if (annotLayerRef.current) {
        annotLayerRef.current.style.opacity = String(annotAlpha);
      }
      if (annotHumanRef.current) {
        annotHumanRef.current.style.left = `${((ANNOT_HUMAN_RECT.x - x0) / winX) * 100}%`;
        annotHumanRef.current.style.top = `${((ANNOT_HUMAN_RECT.y - y0) / winY) * 100}%`;
        annotHumanRef.current.style.width = `${(ANNOT_HUMAN_RECT.w / winX) * 100}%`;
        annotHumanRef.current.style.height = `${(ANNOT_HUMAN_RECT.h / winY) * 100}%`;
      }
      if (annotHumanFillRef.current) {
        annotHumanFillRef.current.style.transform = `scaleX(${lerp(0.06, 1, humanSweep)})`;
      }
      if (annotAgentRef.current) {
        annotAgentRef.current.style.left = `${((ANNOT_AGENT_RECT.x - x0) / winX) * 100}%`;
        annotAgentRef.current.style.top = `${((ANNOT_AGENT_RECT.y - y0) / winY) * 100}%`;
        annotAgentRef.current.style.width = `${(ANNOT_AGENT_RECT.w / winX) * 100}%`;
        annotAgentRef.current.style.transform = `scaleX(${lerp(0.04, 1, agentSweep)})`;
      }
      if (annotBadgeRef.current) {
        annotBadgeRef.current.style.left = `${((ANNOT_BADGE_ANCHOR.x - x0) / winX) * 100}%`;
        annotBadgeRef.current.style.top = `${((ANNOT_BADGE_ANCHOR.y - y0) / winY) * 100}%`;
        annotBadgeRef.current.style.opacity = String(annotAlpha * badgeT);
        annotBadgeRef.current.style.transform = `translate3d(0, ${8 * (1 - badgeT)}px, 0) scale(${lerp(0.72, 1, badgeT)})`;
      }

      // 6. Ch 3 exact 3px pixel rubber-band selection aligned to Equation (1)
      const [ex0, ey0, ex1, ey1] = PAPER_METRICS.eqSelectRect;
      const rbLeftPct = (ex0 - x0) / Math.max(0.001, x1 - x0);
      const rbTopPct = (ey0 - y0) / Math.max(0.001, y1 - y0);
      const rbWidthPct = (ex1 - ex0) / Math.max(0.001, x1 - x0);
      const rbHeightPct = (ey1 - ey0) / Math.max(0.001, y1 - y0);

      if (rubberBandRef.current) {
        rubberBandRef.current.style.left = `${rbLeftPct * 100}%`;
        rubberBandRef.current.style.top = `${rbTopPct * 100}%`;
        rubberBandRef.current.style.width = `${rbWidthPct * 100}%`;
        rubberBandRef.current.style.height = `${rbHeightPct * 100}%`;
        rubberBandRef.current.style.opacity = String(s.dragT);
        const sweepScale = lerp(0.15, 1.0, s.dragT);
        rubberBandRef.current.style.transform = `scale(${sweepScale})`;
      }

      // 7. Signature Moment #2: Flying 2x region.png card lifts off Eq (1) and crosses divider into fx
      if (flyingCardRef.current) {
        const startLeft = liveSheetRect.left + rbLeftPct * liveSheetRect.width;
        const startTop = liveSheetRect.top + rbTopPct * liveSheetRect.height;
        const startW = rbWidthPct * liveSheetRect.width;

        // Measure real drop slot if visible, fallback to pre-measured target
        let endLeft = layout.dropSlotOffset.left;
        let endTop = layout.dropSlotOffset.top;
        let endW = layout.dropSlotOffset.width;
        if (dropSlotRef.current && stickyRef.current) {
          const sr = stickyRef.current.getBoundingClientRect();
          const dr = dropSlotRef.current.getBoundingClientRect();
          if (dr.width > 40) {
            endLeft = dr.left - sr.left;
            endTop = dr.top - sr.top;
            endW = Math.min(dr.width, 368);
          }
        }

        const arcLift =
          Math.sin(s.handoffT * Math.PI) * (layout.isMobile ? 14 : 28);
        const tiltDeg = Math.sin(s.handoffT * Math.PI) * -2.1;
        const flyLeft = lerp(startLeft, endLeft, s.handoffT);
        const flyTop = lerp(startTop, endTop, s.handoffT) - arcLift;
        const flyW = lerp(Math.min(startW, 380), endW, s.handoffT);
        const flyAlpha =
          range01(s.handoffT, 0.0, 0.14) * (1 - range01(s.progress, 0.5, 0.55));

        flyingCardRef.current.style.left = `${flyLeft}px`;
        flyingCardRef.current.style.top = `${flyTop}px`;
        flyingCardRef.current.style.width = `${flyW}px`;
        flyingCardRef.current.style.transform = `rotate(${tiltDeg.toFixed(2)}deg)`;
        flyingCardRef.current.style.opacity = String(flyAlpha);
      }

      // 8. Ch 5 Monumental Wordmark + Copyable CLI Stack Finale
      if (finaleRef.current) {
        finaleRef.current.style.opacity = String(s.finaleT);
        finaleRef.current.style.transform = `translate3d(0, ${28 * (1 - s.finaleT)}px, 0)`;
        if (s.finaleT > 0.35) {
          finaleRef.current.classList.add("interactive");
        } else {
          finaleRef.current.classList.remove("interactive");
        }
      }
    },
    [applyChapterPalette],
  );

  // Mount ONE WebGL2 dual-texture renderer + ONE ScrollTrigger clock (respecting reduced motion)
  useEffect(() => {
    gsap.registerPlugin(ScrollTrigger);
    const mq = window.matchMedia("(prefers-reduced-motion: reduce)");
    reducedMotionRef.current = mq.matches;
    const onMqChange = (e: MediaQueryListEvent) => {
      reducedMotionRef.current = e.matches;
      applyProgress(progressRef.current);
    };
    mq.addEventListener("change", onMqChange);

    measureLayout();

    const canvas = canvasRef.current;
    let renderer: OklabDualRenderer | null = null;
    if (canvas) {
      try {
        renderer = new OklabDualRenderer(canvas);
        rendererRef.current = renderer;
        // Fixed backing resolution capped at DPR 1.5 on mobile / 2 on desktop -> zero scroll reallocations
        const maxDpr = window.innerWidth <= 820 ? 1.5 : 2;
        canvas.width = Math.round(
          Math.max(760, window.innerWidth * 0.58) *
            Math.min(window.devicePixelRatio || 1, maxDpr),
        );
        canvas.height = Math.round(
          Math.max(820, window.innerHeight * 0.84) *
            Math.min(window.devicePixelRatio || 1, maxDpr),
        );
        renderer
          .loadBoth("/specimen/paper-sheet.png", "/specimen/sample-math.png")
          .then(() => {
            applyProgress(progressRef.current);
          })
          .catch(() => {
            setWebglFallback(true);
          });
      } catch {
        setWebglFallback(true);
      }
    }

    // Single clock: skip Lenis inertia under prefers-reduced-motion
    let lenis: Lenis | null = null;
    let onTick: ((time: number) => void) | null = null;
    if (!mq.matches) {
      lenis = new Lenis({ anchors: true });
      lenisRef.current = lenis;
      (window as Window & { __lenis?: Lenis }).__lenis = lenis;
      lenis.on("scroll", ScrollTrigger.update);

      onTick = (time: number) => {
        lenis?.raf(time * 1000);
      };
      gsap.ticker.add(onTick);
      gsap.ticker.lagSmoothing(0);
    }

    const st = ScrollTrigger.create({
      trigger: journeyRef.current,
      start: "top top",
      end: "bottom bottom",
      scrub: true,
      onUpdate: (self) => {
        applyProgress(self.progress);
      },
    });

    const handleResize = () => {
      measureLayout();
      ScrollTrigger.refresh();
      applyProgress(progressRef.current);
    };

    window.addEventListener("resize", handleResize);
    applyProgress(0);

    return () => {
      mq.removeEventListener("change", onMqChange);
      window.removeEventListener("resize", handleResize);
      st.kill();
      if (onTick) gsap.ticker.remove(onTick);
      lenis?.destroy();
      lenisRef.current = null;
      renderer?.destroy();
      rendererRef.current = null;
      document.documentElement.style.removeProperty("--bg");
      document.documentElement.style.removeProperty("--desk-glow");
    };
  }, [applyProgress, measureLayout]);

  // Theme switches repaint the chapter palette without a reload
  useEffect(() => {
    const onTheme = () => applyChapterPalette(lastChapterRef.current);
    window.addEventListener(THEME_EVENT, onTheme);
    return () => window.removeEventListener(THEME_EVENT, onTheme);
  }, [applyChapterPalette]);

  const scrollToChapter = useCallback((target: ChapterId) => {
    const el = journeyRef.current;
    if (!el) return;
    const maxScroll = el.offsetHeight - window.innerHeight;
    const y = Math.round(maxScroll * CHAPTER_STOPS[target]);
    if (lenisRef.current && !reducedMotionRef.current) {
      lenisRef.current.scrollTo(y, {
        immediate: reducedMotionRef.current,
      });
    } else {
      window.scrollTo({
        top: y,
        behavior: reducedMotionRef.current ? "auto" : "smooth",
      });
    }
  }, []);

  const handleCopy = useCallback(async (id: string, cmd: string) => {
    if (!navigator.clipboard) {
      setCopyStatus("Clipboard unavailable; select and copy manually.");
      return;
    }
    try {
      await navigator.clipboard.writeText(cmd);
      setCopiedId(id);
      setCopyStatus(`Copied: ${cmd}`);
      window.setTimeout(() => {
        setCopiedId((cur) => (cur === id ? null : cur));
      }, 1500);
    } catch {
      setCopyStatus("Copy failed; clipboard permission denied.");
    }
  }, []);

  // Optional direct drag-scrub on the Ch 1 paper sheet
  const handleSheetPointer = useCallback(
    (clientX: number) => {
      if (progressRef.current >= 0.1 || !sheetBoxRef.current) return;
      const rect = sheetBoxRef.current.getBoundingClientRect();
      const x = Math.max(
        0.04,
        Math.min(0.96, (clientX - rect.left) / rect.width),
      );
      manualWipeOffsetRef.current = x - 0.49;
      applyProgress(progressRef.current);
    },
    [applyProgress],
  );

  const activeChannel =
    INSTALL_CHANNELS.find((c) => c.id === installChannel) ??
    INSTALL_CHANNELS[0];
  const world = CHAPTER_WORLD[chapter];

  return (
    <div className="hoja-journey" ref={journeyRef} id="top">
      <div className="hoja-sticky" ref={stickyRef}>
        <div className="scroll-rail" aria-hidden="true">
          <div className="scroll-rail-fill" ref={railFillRef} />
        </div>
        <div className="desk-grid" aria-hidden="true" />

        {/* Invisible geometric measurement boxes (read once on mount & resize) */}
        <div className="terminal-measure-layer" aria-hidden="true">
          <div className="measure-split-shell">
            <div className="measure-split-window" ref={measureSplitRef} />
          </div>
          <div className="measure-watch-shell">
            <div className="measure-watch-window" ref={measureWatchRef} />
          </div>
        </div>

        {/* One shared header for /, /docs and /about */}
        <SiteHeader
          chapterSlot={
            <button
              type="button"
              className="chrome-link"
              onClick={() => scrollToChapter(5)}
            >
              Install
            </button>
          }
        />

        <div className="chrome-bottom-left" aria-live="polite">
          <span>{world.telemetry}</span>
        </div>

        <div className="chrome-bottom-right" aria-hidden="true">
          <span>{world.hint}</span>
        </div>

        {/* ===================================================================
            CHAPTER 1: Editorial Copy + Immediate Install & Skill Stack
            =================================================================== */}
        <section
          className="ch1-layer"
          aria-label="Chapter 1: Open anything with your coding agent"
        >
          <div className="ch1-copy" ref={ch1CopyRef}>
            <div className="eyebrow">
              Terminal Reading Desk · Ghostty &amp; Rex · v{VERSION}
            </div>
            <h1 className="display-title">
              {HERO_H1[0]}
              <br />
              <em>{HERO_H1[1]}</em>
            </h1>
            <p className="lead-copy">{HERO_LEAD}</p>

            <div className="hero-install-box">
              <div
                className="hero-install-tabs"
                role="tablist"
                aria-label="Hero install method"
              >
                {INSTALL_CHANNELS.filter((c) => c.id !== "npm").map((ch) => {
                  const active = ch.id === installChannel;
                  return (
                    <button
                      key={ch.id}
                      type="button"
                      role="tab"
                      aria-selected={active}
                      className={`hero-tab-btn ${active ? "active" : ""}`}
                      onClick={() => setInstallChannel(ch.id)}
                    >
                      {ch.label}
                    </button>
                  );
                })}
                <span className="hero-tabs-meta">MIT · Rust</span>
              </div>
              <button
                type="button"
                className="hero-cmd-row"
                onClick={() => handleCopy("hero-install", activeChannel.cmd)}
                aria-label={`Copy install command: ${activeChannel.cmd}`}
              >
                <span className="hero-cmd-text">
                  <span className="prompt">$ </span>
                  {renderInstallChannel(activeChannel.id)}
                </span>
                <span
                  className={`copy-chip ${copiedId === "hero-install" ? "copied" : ""}`}
                >
                  {copiedId === "hero-install" ? "Copied" : "Copy"}
                </span>
              </button>
              <button
                type="button"
                className="hero-cmd-row hero-cmd-skill"
                onClick={() =>
                  handleCopy("hero-skill", AGENT_SKILL_INSTALL_CMD)
                }
                aria-label={`Copy agent skill command: ${AGENT_SKILL_INSTALL_CMD}`}
              >
                <span className="hero-cmd-text">
                  <span className="prompt">$ </span>npx{" "}
                  <span className="syn-s">skills add</span>{" "}
                  <span className="syn-f">crafter-station/hoja</span>
                </span>
                <span className="hero-skill-right">
                  <span className="hero-skill-tag">agent skill</span>
                  <span
                    className={`copy-chip ${copiedId === "hero-skill" ? "copied" : ""}`}
                  >
                    {copiedId === "hero-skill" ? "Copied" : "Copy"}
                  </span>
                </span>
              </button>
            </div>

            <div className="hero-jump-row" aria-label="Jump to demo chapters">
              {CHAPTER_JUMPS.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  className={`hero-jump-chip ${chapter === item.id ? "active" : ""}`}
                  onClick={() => scrollToChapter(item.id)}
                >
                  {item.label}
                </button>
              ))}
            </div>
          </div>

          <div className="hero-anchor-wrap" aria-hidden="true">
            <div className="hero-anchor-box" ref={heroAnchorRef} />
          </div>
        </section>

        {/* ===================================================================
            CHAPTERS 2, 3 & 4: Editorial Headers Above Persistent Terminal
            =================================================================== */}
        <div className="split-headers-band">
          <div className="split-head-item" ref={ch2HeadRef}>
            <div>
              <div className="eyebrow">02 · Citations, Stack &amp; Control</div>
              <h2 className="chapter-title">
                Press ;. <em>Follow every citation.</em>
              </h2>
            </div>
            <p className="chapter-note">
              Per-page auto-crop strips 26% margins, ; fetches arXiv citations
              in the background, and F or hoja ctl search queries every open
              paper without stealing focus.
            </p>
          </div>

          <div className="split-head-item" ref={ch3HeadRef}>
            <div>
              <div className="eyebrow">03 · Pixel Region Agent Handoff</div>
              <h2 className="chapter-title">
                Drag an equation. <em>Paste exact pixels.</em>
              </h2>
            </div>
            <p className="chapter-note">
              Hoja writes a crisp 2× paper-ink PNG and copies its path via OSC
              52. Paste it straight into Claude Code, Codex, or fx.
            </p>
          </div>

          <div className="split-head-item" ref={ch4HeadRef}>
            <div>
              <div className="eyebrow">04 · Bidirectional Study Desk</div>
              <h2 className="chapter-title">
                Your marks solid. <em>Its marks dashed.</em>
              </h2>
            </div>
            <p className="chapter-note">
              Your agent writes highlights and notes into an isolated sidecar
              beside yours: k keeps a mark, v hides agent layers, at ~0.05 ms
              GPU scroll.
            </p>
          </div>
        </div>

        {/* ===================================================================
            SHARED GHOSTTY / REX SPLIT TERMINAL (Ch 2 -> Ch 3 -> Ch 4)
            =================================================================== */}
        <section
          className="terminal-live-window"
          ref={terminalRef}
          aria-label="Ghostty terminal split showing hoja beside a coding agent"
        >
          <div className="terminal-titlebar">
            <div className="traffic-lights" aria-hidden="true">
              <span className="tl-r" />
              <span className="tl-y" />
              <span className="tl-g" />
            </div>
            <div className="titlebar-tabs">
              <span className="titlebar-tab active">
                {chapter === 5
                  ? "hoja sample-math.md --watch"
                  : "hoja 2611.00402"}
              </span>
              <span className="titlebar-tab">
                {chapter === 5 ? "papers/attention.md" : "fx · transformer"}
              </span>
            </div>
            <div className="titlebar-right">
              {chapter === 5
                ? "obsidian · --watch"
                : chapter === 4
                  ? "annot layer · fx sidecar"
                  : chapter === 3
                    ? "OSC 52 · 2× region.png"
                    : "stack 1/2* · ctl socket"}
            </div>
          </div>

          <div className="terminal-split-body">
            {/* Left pane: persistent WebGL canvas docks pixel-exact here */}
            <div className="pane-paper-frame">
              <div className="pane-paper-canvas-target">
                <div className="crop-rail-bar" ref={cropRailRef}>
                  <span>
                    <strong>AUTO-CROP</strong> −25.9% margin ·{" "}
                    <strong>; HINTS</strong> a cite · A bg-fetch → 1/2*
                  </span>
                  <span>fit-w · 148%</span>
                </div>
              </div>
              <div className="hoja-statusbar">
                <span>
                  {chapter === 5 ? (
                    <>
                      sample-math.md &nbsp; p 1/1 &nbsp; 100% &nbsp;{" "}
                      <span className="mode-pill">[fit-w|crop|theme]</span>
                    </>
                  ) : chapter === 4 ? (
                    <>
                      2611.00402.pdf &nbsp; p 1/1 &nbsp; 148% &nbsp;{" "}
                      <span className="mode-pill">[fit-w|crop|theme]</span>{" "}
                      <span className="annot-count">2/4*</span>
                    </>
                  ) : chapter === 3 ? (
                    "copied path → ~/.cache/hoja/handoff/1764389120-p1/region.png"
                  ) : (
                    <>
                      2611.00402.pdf &nbsp; p 1/1 &nbsp; 148% &nbsp;{" "}
                      <span className="mode-pill">[fit-w|crop|theme]</span>{" "}
                      <span className="annot-count">1/2*</span>
                    </>
                  )}
                </span>
                <span className="hints">
                  {chapter === 5 ? (
                    "typst live watch · 98ms"
                  ) : chapter === 4 ? (
                    <span className="annot-status-pill">
                      100+fps · 0.05ms · gpu
                    </span>
                  ) : chapter === 3 ? (
                    "OSC 52 clipboard"
                  ) : (
                    ";: hints · F: stack search · b: switch"
                  )}
                </span>
              </div>
            </div>

            <div className="split-divider" aria-hidden="true" />

            {/* Right pane: Ch 2 ctl stack/search -> Ch 3 3-step handoff -> Ch 4 real annot CLI -> Ch 5 obsidian + watch */}
            <div className="pane-right-stage">
              {/* Ch 2 right pane */}
              <div className="pane-right-layer" ref={paneCh2Ref}>
                <div className="agent-header">
                  <span className="agent-name">fx · coding agent</span>
                  <span>stack · 2 docs · no focus stolen</span>
                </div>
                <div className="agent-stream">
                  <div>
                    <span className="syn-o">›</span>{" "}
                    <em>
                      &ldquo;Which open paper ablates scaling? Queue the cited
                      one in the background.&rdquo;
                    </em>
                  </div>
                  <div className="code-card">
                    <div className="code-card-label">
                      <span>hoja ctl</span>
                      <span>control socket</span>
                    </div>
                    <span className="syn-o">$</span> hoja{" "}
                    <span className="syn-s">ctl search</span>{" "}
                    <span className="syn-f">&quot;ablation&quot;</span>{" "}
                    <span className="syn-o">--limit</span> 20{" "}
                    <span className="syn-o">--json</span>
                    <br />
                    <span className="syn-o">$</span> hoja{" "}
                    <span className="syn-s">ctl open</span>{" "}
                    <span className="syn-f">1706.03762</span>{" "}
                    <span className="syn-c"># queued as 1/2*</span>
                    <br />
                    <span className="syn-o">$</span> hoja{" "}
                    <span className="syn-s">ctl peek</span>{" "}
                    <span className="syn-o">--text</span>
                  </div>
                  <div>
                    <span className="syn-o">›</span> Queued{" "}
                    <span className="syn-f">Attention Is All You Need</span>{" "}
                    behind your active page. Press <kbd>]</kbd> when ready.
                  </div>
                </div>
                <div className="agent-footer">
                  <span>HOJA_ANCHOR paired</span>
                  <span>F cross-stack search</span>
                </div>
              </div>

              {/* Ch 3 right pane: honest 3-step handoff */}
              <div
                className="pane-right-layer"
                ref={paneCh3Ref}
                style={{ opacity: 0 }}
              >
                <div className="agent-header">
                  <span className="agent-name">fx · coding agent</span>
                  <span>Cmd+V path pasted</span>
                </div>
                <div className="agent-stream">
                  <div
                    className="handoff-steps"
                    aria-label="Handoff workflow steps"
                  >
                    <span
                      className={`handoff-step ${pasteStep >= 1 ? "active" : ""}`}
                    >
                      1 Select region
                    </span>
                    <span aria-hidden="true">→</span>
                    <span
                      className={`handoff-step ${pasteStep >= 2 ? "active" : ""}`}
                    >
                      2 Copy path (OSC 52)
                    </span>
                    <span aria-hidden="true">→</span>
                    <span
                      className={`handoff-step ${pasteStep >= 3 ? "active" : ""}`}
                    >
                      3 Paste into agent
                    </span>
                  </div>

                  <div>
                    <span className="syn-o">›</span> Pasted image path:
                    <br />
                    <span className="agent-path">
                      ~/.cache/hoja/handoff/1764389120-p1/region.png
                    </span>
                  </div>

                  {/* Dedicated landing slot where the flying 2x region.png card docks */}
                  <div className="handoff-drop-slot" ref={dropSlotRef} />

                  <div ref={agentRespRef} style={{ opacity: 0 }}>
                    <div className="code-card">
                      <div className="code-card-label">
                        <span>Example agent transcription</span>
                        <span>Equation (1)</span>
                      </div>
                      <span className="syn-m">
                        \operatorname{"{Attention}"}(Q, K, V) =
                      </span>
                      <br />
                      &nbsp;&nbsp;
                      <span className="syn-m">
                        \operatorname{"{softmax}"}\!\left(\frac{"{Q K^\\top}"}
                        {"{\\sqrt{d_k}}"}\right) V
                      </span>
                    </div>
                  </div>
                </div>
                <div className="agent-footer">
                  <span>region.png · selection.md · meta.json</span>
                  <span>2× paper ink</span>
                </div>
              </div>

              {/* Ch 4 right pane: real human prompt + valid CLI call + real response shape */}
              <div
                className="pane-right-layer"
                ref={paneCh4Ref}
                style={{ opacity: 0 }}
              >
                <div className="agent-header">
                  <span className="agent-name">fx · study-1</span>
                  <span className="syn-s">sidecar · applied</span>
                </div>
                <div className="agent-stream">
                  <div>
                    <span className="syn-o">›</span>{" "}
                    <em>
                      &ldquo;Mark key claim amber, caveats rose, and Eq 1
                      sky.&rdquo;
                    </em>
                  </div>
                  <div className="annot-cmd">
                    <span className="syn-o">$</span> hoja{" "}
                    <span className="syn-s">annot apply</span>{" "}
                    <span className="syn-o">--active</span> -{" "}
                    <span className="syn-o">--by</span> fx{" "}
                    <span className="syn-o">--batch</span>{" "}
                    <span className="syn-f">study-1</span> &lt; marks.json
                  </div>
                  <div className="code-card">
                    <div className="code-card-label">
                      <span>&lt;hash&gt;.fx.json</span>
                      <span>isolated agent layer</span>
                    </div>
                    {"{"}
                    <br />
                    &nbsp;&nbsp;<span className="syn-s">
                      &quot;ok&quot;
                    </span>: <span className="syn-o">true</span>,{" "}
                    <span className="syn-s">&quot;layer&quot;</span>:{" "}
                    <span className="syn-s">&quot;fx&quot;</span>,
                    <br />
                    &nbsp;&nbsp;<span className="syn-s">&quot;batch&quot;</span>
                    : <span className="syn-s">&quot;study-1&quot;</span>,{" "}
                    <span className="syn-s">&quot;dry_run&quot;</span>:{" "}
                    <span className="syn-o">false</span>,
                    <br />
                    &nbsp;&nbsp;<span className="syn-s">&quot;added&quot;</span>
                    : <span className="syn-o">[4 marks]</span>,{" "}
                    <span className="syn-s">
                      &quot;skipped_duplicates&quot;
                    </span>
                    : <span className="syn-o">0</span>
                    <br />
                    {"}"}
                  </div>
                  <div className="annot-keys">
                    Press <kbd>k</kbd> to keep · <kbd>v</kbd> to hide ·{" "}
                    <span className="syn-f">
                      npx skills add crafter-station/hoja
                    </span>
                  </div>
                </div>
                <div className="agent-footer">
                  <span>human solid · agent dashed</span>
                  <span>never touches &lt;hash&gt;.json</span>
                </div>
              </div>

              {/* Ch 5 right pane: Obsidian literature note export + live watch */}
              <div
                className="pane-right-layer pane-watch"
                ref={paneWatchRef}
                style={{ opacity: 0 }}
              >
                <div className="agent-header">
                  <span className="agent-name">papers/attention.md</span>
                  <span className="syn-s">obsidian · --watch</span>
                </div>
                <div className="agent-stream">
                  <div className="code-card">
                    <div className="code-card-label">
                      <span>hoja annot export --obsidian</span>
                      <span>0600 atomic</span>
                    </div>
                    <span className="syn-c">---</span>
                    <br />
                    <span className="syn-s">title</span>: Attention Is All You
                    Need
                    <br />
                    <span className="syn-s">exported</span>: 2026-11-30
                    <br />
                    <span className="syn-c">---</span>
                    <br />
                    <span className="syn-o">## Page 1</span>
                    <br />
                    <span className="syn-m">
                      $$\operatorname{"{Attention}"}(Q, K, V) =
                    </span>
                    <br />
                    &nbsp;&nbsp;
                    <span className="syn-m">
                      \operatorname{"{softmax}"}(QK^T / \sqrt{"{d_k}"}) V$$
                    </span>
                  </div>
                </div>
                <div className="agent-footer">
                  <span>cmarker + mitex · 98ms</span>
                  <span>--watch</span>
                </div>
              </div>
            </div>
          </div>
        </section>

        {/* ===================================================================
            THE SINGLE PERSISTENT WEBGL2 SHEET (Ch 1 -> Ch 2 -> Ch 3 -> Ch 4 -> Ch 5)
            =================================================================== */}
        <div
          className="persistent-sheet-box"
          ref={sheetBoxRef}
          onPointerDown={(e) => {
            if (progressRef.current >= 0.1) return;
            draggingWipeRef.current = true;
            e.currentTarget.setPointerCapture(e.pointerId);
            handleSheetPointer(e.clientX);
          }}
          onPointerMove={(e) => {
            if (draggingWipeRef.current) handleSheetPointer(e.clientX);
          }}
          onPointerUp={() => {
            draggingWipeRef.current = false;
          }}
        >
          <div className="wipe-vernier-top" ref={vernierTopRef}>
            <span>
              <span className="swatch swatch-paper" />
              Paper · L 1.00
            </span>
            <span className="tick" />
            <span style={{ color: "var(--accent)" }}>
              <span className="swatch swatch-glass" />
              OKLab Theme · #18181b
            </span>
          </div>

          {webglFallback ? (
            <img
              src="/specimen/paper-sheet.png"
              alt="Typeset arXiv paper specimen rendered by hoja"
              style={{
                width: "100%",
                height: "100%",
                objectFit: "cover",
                borderRadius: "inherit",
              }}
            />
          ) : (
            <canvas
              ref={canvasRef}
              aria-label="Live WebGL2 OKLab ink transfer rendering of the arXiv paper and live Markdown sheet"
            />
          )}

          {/* Ch 2: color-coded ; link-hint chips pinned to citation UV */}
          <div className="hint-layer" ref={hintLayerRef} aria-hidden="true">
            <div className="hint-chip hint-chip-sky" ref={hintSkyRef}>
              a · [1]
            </div>
            <div className="hint-chip hint-chip-mint" ref={hintMintRef}>
              A · arXiv:1706.03762
            </div>
          </div>

          {/* Ch 4: solid human bar, dashed agent underline, hollow agent badge */}
          <div className="annot-layer" ref={annotLayerRef} aria-hidden="true">
            <div className="annot-human-mark" ref={annotHumanRef}>
              <span className="annot-human-fill" ref={annotHumanFillRef} />
            </div>
            <div className="annot-agent-underline" ref={annotAgentRef} />
            <div className="annot-agent-badge" ref={annotBadgeRef}>
              fx
            </div>
          </div>

          <div className="paper-rim" ref={paperRimRef} aria-hidden="true" />

          <div className="wipe-vernier-bottom" ref={vernierBottomRef}>
            <span>src/recolor.rs · drag or scroll to scrub OKLab transfer</span>
          </div>

          {/* Ch 3 exact 3px pixel rubber-band selection over Equation (1) */}
          <div
            className="rubber-band-live"
            ref={rubberBandRef}
            aria-hidden="true"
          >
            <div className="rubber-band-tag">684 × 192 px · 2× region.png</div>
          </div>
        </div>

        {/* Signature Moment #2: Physically flying 2x paper-ink Equation (1) crop */}
        <div
          className="flying-region-card"
          ref={flyingCardRef}
          aria-hidden="true"
        >
          <div className="flying-region-header">
            <span>
              <strong>region.png</strong> · 2× paper ink
            </span>
            <span>OSC 52 →</span>
          </div>
          <img
            src="/specimen/region-eq1.png"
            alt="Cropped Equation 1 in 2x paper ink"
          />
        </div>

        {/* ===================================================================
            CHAPTER 5 FINALE: Monumental Wordmark ABOVE Copyable CLI Stack
            =================================================================== */}
        <section
          className="finale-layer"
          ref={finaleRef}
          id="install"
          aria-label="Install hoja"
        >
          <div className="finale-wordmark-row">
            <HojaMark size={46} />
            <span className="finale-wordmark">hoja</span>
          </div>

          <p className="finale-sub">{FINALE_SUB}</p>

          <section className="install-stack" aria-label="CLI install commands">
            <div
              className="install-tabs"
              role="tablist"
              aria-label="Install method"
            >
              {INSTALL_CHANNELS.map((ch) => {
                const active = ch.id === installChannel;
                return (
                  <button
                    key={ch.id}
                    type="button"
                    role="tab"
                    aria-selected={active}
                    className={`install-tab-btn ${active ? "active" : ""}`}
                    onClick={() => setInstallChannel(ch.id)}
                  >
                    {ch.label}
                  </button>
                );
              })}
              <span className="install-tabs-meta" aria-hidden="true">
                v{VERSION} · MIT
              </span>
            </div>

            {(() => {
              const rows: InstallCommand[] = [
                {
                  id: `install-${activeChannel.id}`,
                  cmd: activeChannel.cmd,
                  note: activeChannel.note,
                  render: renderInstallChannel(activeChannel.id),
                },
                ...POST_INSTALL_COMMANDS,
              ];
              return rows.map((item) => {
                const isCopied = copiedId === item.id;
                return (
                  <button
                    key={item.id}
                    type="button"
                    className="install-row-btn"
                    onClick={() => handleCopy(item.id, item.cmd)}
                    aria-label={`Copy command: ${item.cmd}`}
                  >
                    <span className="install-cmd">
                      <span className="p" aria-hidden="true">
                        $
                      </span>{" "}
                      <span>{item.render}</span>
                    </span>{" "}
                    <span className="install-right">
                      <span className="install-note">{item.note}</span>{" "}
                      <span className={`copy-chip ${isCopied ? "copied" : ""}`}>
                        {isCopied ? "Copied" : "Copy"}
                      </span>
                    </span>
                  </button>
                );
              });
            })()}
          </section>

          <p
            aria-live="polite"
            style={{
              position: "absolute",
              width: 1,
              height: 1,
              overflow: "hidden",
              clipPath: "inset(50%)",
            }}
          >
            {copyStatus}
          </p>
        </section>
      </div>
    </div>
  );
}
