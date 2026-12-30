#!/usr/bin/env bash
# Build, bundle, sign inside-out, and optionally launch Hoja.app.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
MACOS_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_DIR="$(cd "$MACOS_DIR/.." && pwd)"
ENGINE_DIR="$REPO_DIR/board-engine"

LAUNCH=0
INSTALL=0
for arg in "$@"; do
  case "$arg" in
    --launch) LAUNCH=1 ;;
    --install) INSTALL=1 ;;
  esac
done

if [[ -z "${DEVELOPER_DIR:-}" && -d "/Applications/Xcode.app/Contents/Developer" ]]; then
  export DEVELOPER_DIR="/Applications/Xcode.app/Contents/Developer"
fi

echo "==> Building hoja CLI helper (release)..."
cargo build --release --manifest-path "$REPO_DIR/Cargo.toml"

echo "==> Building hoja-board Rust engine (release)..."
cargo build --release --manifest-path "$ENGINE_DIR/Cargo.toml"

echo "==> Building HojaApp macOS Metal app (release)..."
(cd "$MACOS_DIR" && swift build -c release)

PDFIUM="${HOJA_PDFIUM_PATH:-}"
if [[ -z "$PDFIUM" ]]; then
  for cand in \
    "$HOME/Library/Caches/hoja/lib/libpdfium.dylib" \
    "$HOME/Library/Caches/resmapdf/lib/libpdfium.dylib" \
    "/opt/homebrew/lib/libpdfium.dylib"; do
    if [[ -f "$cand" ]]; then
      PDFIUM="$cand"
      break
    fi
  done
fi
if [[ -z "$PDFIUM" || ! -f "$PDFIUM" ]]; then
  echo "error: libpdfium.dylib not found." >&2
  exit 1
fi

APP="${HOJA_APP_PATH:-$MACOS_DIR/dist/Hoja.app}"
mkdir -p "$(dirname "$APP")"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Helpers" "$APP/Contents/Frameworks" "$APP/Contents/Resources"

cp "$MACOS_DIR/.build/release/HojaApp" "$APP/Contents/MacOS/HojaApp"
cp "$ENGINE_DIR/target/release/hoja-board" "$APP/Contents/Helpers/hoja-board"
cp "$REPO_DIR/target/release/hoja" "$APP/Contents/Helpers/hoja"
cp "$PDFIUM" "$APP/Contents/Frameworks/libpdfium.dylib"
cp "$MACOS_DIR/Resources/Info.plist" "$APP/Contents/Info.plist"
if [[ -f "$MACOS_DIR/Resources/AppIcon.icns" ]]; then
  cp "$MACOS_DIR/Resources/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"
fi
chmod +x "$APP/Contents/MacOS/HojaApp" "$APP/Contents/Helpers/hoja-board" "$APP/Contents/Helpers/hoja"

IDENTITY="${HOJA_SIGN_IDENTITY:-DA950AB41B8514EF73B16E842311AA698201F05E}"
if ! security find-identity -v -p codesigning 2>/dev/null | grep -q "$IDENTITY"; then
  IDENTITY="-"
fi
echo "==> Signing inside-out with identity: $IDENTITY"
codesign --force --sign "$IDENTITY" "$APP/Contents/Frameworks/libpdfium.dylib"
codesign --force --sign "$IDENTITY" "$APP/Contents/Helpers/hoja-board"
codesign --force --sign "$IDENTITY" "$APP/Contents/Helpers/hoja"
codesign --force --sign "$IDENTITY" "$APP"
codesign --verify --deep --strict "$APP"
echo "==> Built and verified: $APP"

if [[ "$INSTALL" -eq 1 ]]; then
  mkdir -p "$HOME/Applications" "$HOME/.local/bin"
  pkill -x HojaApp 2>/dev/null || true
  sleep 0.2
  rm -rf "$HOME/Applications/Hoja.app"
  cp -R "$APP" "$HOME/Applications/Hoja.app"
  cp "$SCRIPT_DIR/hoja-mac" "$HOME/.local/bin/hoja-mac"
  cp "$REPO_DIR/target/release/hoja" "$HOME/.local/bin/hoja"
  chmod +x "$HOME/.local/bin/hoja-mac" "$HOME/.local/bin/hoja"
  echo "==> Installed: $HOME/Applications/Hoja.app + $HOME/.local/bin/{hoja-mac,hoja}"
fi

if [[ "$LAUNCH" -eq 1 ]]; then
  pkill -x HojaApp || true
  if [[ "$INSTALL" -eq 1 ]]; then
    open "$HOME/Applications/Hoja.app"
  else
    open "$APP"
  fi
fi
