#!/usr/bin/env bash
# Build Ferry for Windows from WSL, copy it into the Windows install folder
# and start it.
#
#   scripts/dev.sh              debug build, then launch
#   scripts/dev.sh release      optimised build, then launch
#   scripts/dev.sh debug no-run build and copy only
set -euo pipefail
cd "$(dirname "$0")/.."

PROFILE="${1:-debug}"
RUN="${2:-run}"
TARGET=x86_64-pc-windows-msvc

# llvm-rc (Windows resource compiler) lives here on Ubuntu.
export PATH="/usr/lib/llvm-18/bin:$PATH"

if [ "$PROFILE" = release ]; then
  cargo xwin build --release --target "$TARGET" -p ferry
else
  cargo xwin build --target "$TARGET" -p ferry
fi

DEST="$(scripts/win-dir.sh)"
mkdir -p "$DEST"

# A running copy keeps the .exe locked, so stop it before replacing.
taskkill.exe /IM ferry.exe /F >/dev/null 2>&1 || true
sleep 0.3
rm -f "$DEST"/ferry-old*.exe # left by an update made while the app was open
cp "target/$TARGET/$PROFILE/ferry.exe" "$DEST/ferry.exe"
echo "Installed to $DEST/ferry.exe"

if [ "$RUN" = run ]; then
  cd "$DEST"
  exec ./ferry.exe
fi
