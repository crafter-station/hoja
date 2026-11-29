#!/usr/bin/env node
import { createHash } from "node:crypto";
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { homedir, platform, arch } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const REPO = "crafter-station/hoja";
const PKG_PATH = join(dirname(fileURLToPath(import.meta.url)), "..", "package.json");
const VERSION = JSON.parse(readFileSync(PKG_PATH, "utf8")).version;
const TAG = `v${VERSION}`;

function resolveTarget() {
  const osMap = {
    darwin: "apple-darwin",
    linux: "unknown-linux-gnu",
  };
  const archMap = {
    arm64: "aarch64",
    x64: "x86_64",
  };
  const osPart = osMap[platform()];
  const archPart = archMap[arch()];
  if (!osPart || !archPart) {
    console.error(`@crafter/hoja: unsupported platform ${platform()}-${arch()}`);
    process.exit(1);
  }
  return `${archPart}-${osPart}`;
}

function cacheDir() {
  if (platform() === "darwin") {
    return join(homedir(), "Library", "Caches", "hoja", "bin", TAG);
  }
  const xdg = process.env.XDG_CACHE_HOME || join(homedir(), ".cache");
  return join(xdg, "hoja", "bin", TAG);
}

async function fetchBuffer(url) {
  const res = await fetch(url, {
    headers: { "User-Agent": `hoja-npm/${VERSION}` },
    redirect: "follow",
  });
  if (!res.ok) {
    throw new Error(`HTTP ${res.status} downloading ${url}`);
  }
  return Buffer.from(await res.arrayBuffer());
}

async function ensureBinary() {
  const target = resolveTarget();
  const dir = cacheDir();
  const binPath = join(dir, "hoja");
  if (existsSync(binPath)) {
    return binPath;
  }

  mkdirSync(dir, { recursive: true });
  const asset = `hoja-${TAG}-${target}.tar.gz`;
  const base = `https://github.com/${REPO}/releases/download/${TAG}`;

  process.stderr.write(`@crafter/hoja: downloading hoja ${TAG} (${target})...\n`);
  const [tarBytes, checksumsBuf] = await Promise.all([
    fetchBuffer(`${base}/${asset}`),
    fetchBuffer(`${base}/checksums.txt`),
  ]);

  const checksums = checksumsBuf.toString("utf8");
  const expectedLine = checksums
    .split(/\r?\n/)
    .map((l) => l.trim().split(/\s+/))
    .find((parts) => parts.length >= 2 && parts[1] === asset);

  if (!expectedLine) {
    throw new Error(`checksum not found for ${asset}`);
  }

  const actual = createHash("sha256").update(tarBytes).digest("hex");
  if (actual !== expectedLine[0]) {
    throw new Error(`SHA-256 mismatch for ${asset}`);
  }

  const tmpDir = join(dir, `.extract-${process.pid}`);
  mkdirSync(tmpDir, { recursive: true });
  try {
    const tgzPath = join(tmpDir, asset);
    writeFileSync(tgzPath, tarBytes);
    execFileSync("tar", ["-xzf", tgzPath, "-C", tmpDir], { stdio: "inherit" });
    const extracted = join(tmpDir, "hoja");
    chmodSync(extracted, 0o755);
    renameSync(extracted, binPath);
  } finally {
    rmSync(tmpDir, { recursive: true, force: true });
  }

  return binPath;
}

const bin = await ensureBinary().catch((err) => {
  console.error(`@crafter/hoja: ${err.message}`);
  process.exit(1);
});

const result = spawnSync(bin, process.argv.slice(2), { stdio: "inherit" });
if (result.error) {
  console.error(`@crafter/hoja: failed to launch ${bin}: ${result.error.message}`);
  process.exit(1);
}
process.exit(result.status ?? 0);
