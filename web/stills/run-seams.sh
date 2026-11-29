#!/usr/bin/env bash
set -euo pipefail

URL=${1:-http://127.0.0.1:3456}
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
OUT_BASE="${SCRIPT_DIR}/seams"
export AGENT_BROWSER_NAMESPACE="hoja-web"

capture_seams() {
  local label=$1
  local w=$2
  local h=$3
  local n=24
  local out="${OUT_BASE}/${label}"
  mkdir -p "$out"

  agent-browser close >/dev/null 2>&1 || true
  agent-browser --headed open "$URL" >/dev/null
  agent-browser set viewport "$w" "$h" >/dev/null
  agent-browser wait 1800 >/dev/null

  local max
  max=$(agent-browser eval "document.documentElement.scrollHeight - window.innerHeight" | tr -d '"')
  local sw
  sw=$(agent-browser eval "document.documentElement.scrollWidth" | tr -d '"')
  echo "${label}: scrollHeight-innerHeight=${max}, scrollWidth=${sw}"

  for i in $(seq 0 $((n - 1))); do
    local y=$((max * i / (n - 1)))
    agent-browser eval "window.__lenis ? window.__lenis.scrollTo(${y}, { immediate: true }) : window.scrollTo(0, ${y})" >/dev/null
    agent-browser wait 260 >/dev/null
    agent-browser screenshot "${out}/frame-$(printf %02d "$i").png" >/dev/null
  done

  # Build 6x4 contact sheet without freetype dependency
  local tw=$((w / 4))
  local th=$((h / 4))
  magick \
    \( "${out}"/frame-00.png "${out}"/frame-01.png "${out}"/frame-02.png "${out}"/frame-03.png "${out}"/frame-04.png "${out}"/frame-05.png -resize "${tw}x${th}!" -bordercolor '#27272a' -border 2 +append \) \
    \( "${out}"/frame-06.png "${out}"/frame-07.png "${out}"/frame-08.png "${out}"/frame-09.png "${out}"/frame-10.png "${out}"/frame-11.png -resize "${tw}x${th}!" -bordercolor '#27272a' -border 2 +append \) \
    \( "${out}"/frame-12.png "${out}"/frame-13.png "${out}"/frame-14.png "${out}"/frame-15.png "${out}"/frame-16.png "${out}"/frame-17.png -resize "${tw}x${th}!" -bordercolor '#27272a' -border 2 +append \) \
    \( "${out}"/frame-18.png "${out}"/frame-19.png "${out}"/frame-20.png "${out}"/frame-21.png "${out}"/frame-22.png "${out}"/frame-23.png -resize "${tw}x${th}!" -bordercolor '#27272a' -border 2 +append \) \
    -append "${out}/contact-sheet.png"

  agent-browser close >/dev/null 2>&1 || true
  echo "WROTE: ${out}/contact-sheet.png"
}

capture_seams "1440x900" 1440 900
capture_seams "390x844" 390 844
