import { describe, expect, test } from "bun:test";
import { spawnSync } from "node:child_process";
import { VERIFIED_HOJA_COMMANDS } from "./site-commands";

function hasHojaBinary(): boolean {
  const res = spawnSync("hoja", ["--version"], { encoding: "utf8" });
  return res.status === 0;
}

describe("site-commands honesty invariant", () => {
  test("every command has a unique id and non-empty command string", () => {
    const ids = new Set<string>();
    for (const entry of VERIFIED_HOJA_COMMANDS) {
      expect(ids.has(entry.id)).toBe(false);
      ids.add(entry.id);
      expect(entry.cmd.startsWith("hoja")).toBe(true);
      expect(entry.cmd.includes("--annot")).toBe(false);
    }
  });

  test("annot apply command always supplies an input file or stdin dash", () => {
    const apply = VERIFIED_HOJA_COMMANDS.find((c) => c.id === "annot-apply");
    expect(apply).toBeDefined();
    expect(apply?.cmd).toContain(" - ");
  });

  test("every subcommand and flag exists in the live hoja --help output", () => {
    if (!hasHojaBinary()) {
      return;
    }

    const helpCache = new Map<string, string>();
    for (const entry of VERIFIED_HOJA_COMMANDS) {
      const key = entry.subcommand.join(" ");
      let help = helpCache.get(key);
      if (help === undefined) {
        const res = spawnSync("hoja", [...entry.subcommand, "--help"], {
          encoding: "utf8",
        });
        expect(res.status).toBe(0);
        help = `${res.stdout}\n${res.stderr}`;
        helpCache.set(key, help);
      }

      for (const flag of entry.requiredFlags) {
        expect(help.includes(flag)).toBe(true);
      }
    }
  });
});
