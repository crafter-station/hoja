#!/usr/bin/env bash
set -euo pipefail

ROUND=${1:-round1}
BASE_URL=${2:-http://127.0.0.1:4173/stills/}
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
OUT_DIR="${SCRIPT_DIR}/${ROUND}"
export AGENT_BROWSER_NAMESPACE="hoja-web"

mkdir -p "$OUT_DIR"

capture_viewport() {
  local label=$1
  local w=$2
  local h=$3

  agent-browser set viewport "$w" "$h" >/dev/null
  for ch in 1 2 3 4; do
    agent-browser open "${BASE_URL}?chapter=${ch}" >/dev/null
    agent-browser set viewport "$w" "$h" >/dev/null
    agent-browser wait 900 >/dev/null
    local ready
    ready=$(agent-browser eval "JSON.stringify({ready: window.__HOJA_STILL_READY__ || 0, sw: document.documentElement.scrollWidth, iw: window.innerWidth, sh: document.documentElement.scrollHeight, ih: window.innerHeight})" 2>/dev/null || echo "{}")
    echo "${label} ch${ch}: ${ready}"
    agent-browser screenshot "${OUT_DIR}/ch${ch}-${label}.png" >/dev/null
  done
}

# Start isolated browser session cleanly
agent-browser close >/dev/null 2>&1 || true
agent-browser --headed open "${BASE_URL}?chapter=1" >/dev/null
agent-browser wait 1200 >/dev/null

capture_viewport "1440x900" 1440 900
capture_viewport "390x844" 390 844

# Build 2x2 desktop contact sheet and 4x1 mobile contact sheet without freetype dependency
magick \
  \( "${OUT_DIR}/ch1-1440x900.png" "${OUT_DIR}/ch2-1440x900.png" -resize 720x450\! -bordercolor '#18181b' -border 4 +append \) \
  \( "${OUT_DIR}/ch3-1440x900.png" "${OUT_DIR}/ch4-1440x900.png" -resize 720x450\! -bordercolor '#18181b' -border 4 +append \) \
  -append "${OUT_DIR}/contact-desktop.png"

magick \
  "${OUT_DIR}/ch1-390x844.png" \
  "${OUT_DIR}/ch2-390x844.png" \
  "${OUT_DIR}/ch3-390x844.png" \
  "${OUT_DIR}/ch4-390x844.png" \
  -bordercolor '#18181b' -border 5 +append "${OUT_DIR}/contact-mobile.png"

agent-browser close >/dev/null 2>&1 || true
echo "DONE: ${OUT_DIR}"
