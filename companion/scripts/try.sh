#!/usr/bin/env bash
# Start the installed Ferry against a throw-away profile, in the background
# (it does not take the keyboard focus). Development aid.
#
#   scripts/try.sh [start-screen]     e.g. phone, settings, feed, add
#
# The profile lives in %TEMP%\ferry-test and borrows the helper tools of
# the real profile, so nothing large is downloaded twice.
#
#   FERRY_FAKE_PHONE=1   use a pretend phone (a folder) instead of adb;
#                        scripts/phone.sh plugs it in and out
set -euo pipefail
cd "$(dirname "$0")/.."
DEST="$(scripts/win-dir.sh)"
WIN() { (cd /mnt/c && cmd.exe /c "echo $1" 2>/dev/null | tr -d '\r'); }
TEST="$(wslpath "$(WIN %TEMP%)")/ferry-test"
REAL_TOOLS="$(wslpath "$(WIN %LOCALAPPDATA%)")/Ferry/tools"
mkdir -p "$TEST/data" "$TEST/phone"

(cd /mnt/c && taskkill.exe /IM ferry.exe /F >/dev/null 2>&1) || true
sleep 0.3

export FERRY_DATA_DIR="$TEST/data" FERRY_BACKGROUND=1
export WSLENV="FERRY_DATA_DIR/p:FERRY_BACKGROUND:FERRY_START"
if [ -d "$REAL_TOOLS" ]; then
  export FERRY_TOOLS_DIR="$REAL_TOOLS"
  WSLENV="$WSLENV:FERRY_TOOLS_DIR/p"
fi
if [ -n "${FERRY_FAKE_PHONE:-}" ]; then
  export FERRY_ADB="$TEST/fake-adb.exe" FAKE_PHONE_DIR="$TEST/phone"
  WSLENV="$WSLENV:FERRY_ADB/p:FAKE_PHONE_DIR/p"
fi
[ -n "${1:-}" ] && export FERRY_START="$1"
cd "$DEST"
exec ./ferry.exe
