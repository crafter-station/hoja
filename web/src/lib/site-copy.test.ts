import { describe, expect, test } from "bun:test";
import {
  CH1_TELEMETRY,
  DESCRIPTION,
  ENTITY_IDS,
  FINALE_SUB,
  HERO_H1,
  HERO_LEAD,
  OG_ALT,
  TITLE,
} from "./site-copy";

const EM_DASH = "\u2014";

describe("site copy budgets", () => {
  test("title fits a search result line", () => {
    expect(TITLE.length).toBeLessThanOrEqual(60);
  });

  test("description stays inside the meta description window", () => {
    expect(DESCRIPTION.length).toBeGreaterThanOrEqual(120);
    expect(DESCRIPTION.length).toBeLessThanOrEqual(160);
  });

  test("hero headline has two nowrap lines within 18 chars each", () => {
    expect(HERO_H1.length).toBe(2);
    for (const line of HERO_H1) {
      expect(line.length).toBeLessThanOrEqual(18);
    }
  });

  test("chapter telemetry fits the bottom-left chrome", () => {
    expect(CH1_TELEMETRY.length).toBeLessThanOrEqual(46);
  });

  test("no em dashes in shared copy", () => {
    const samples = [
      TITLE,
      DESCRIPTION,
      OG_ALT,
      ...HERO_H1,
      HERO_LEAD,
      CH1_TELEMETRY,
      FINALE_SUB,
    ];
    for (const sample of samples) {
      expect(sample.includes(EM_DASH)).toBe(false);
    }
  });

  test("entity ids stay verbatim for the JSON-LD graph", () => {
    expect(ENTITY_IDS).toEqual({
      organization: "https://crafter.run/#organization",
      person: "https://www.railly.dev/#person",
      website: "https://hoja.crafter.run/#website",
      app: "https://hoja.crafter.run/#app",
      source: "https://hoja.crafter.run/#source",
      aboutPage: "https://hoja.crafter.run/about#page",
      aboutBreadcrumb: "https://hoja.crafter.run/about#breadcrumb",
      aboutFaq: "https://hoja.crafter.run/about#faq",
    });
  });
});
