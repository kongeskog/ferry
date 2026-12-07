#!/usr/bin/env bash
# The pretend phone used with FERRY_FAKE_PHONE=1 scripts/try.sh.
#   scripts/phone.sh in      plug it in
#   scripts/phone.sh out     unplug it
#   scripts/phone.sh wifi on|off   put it on, or take it off, the Wi-Fi network
#   scripts/phone.sh restart       restart it (it stops listening on Wi-Fi)
#   scripts/phone.sh ls      list what is on it
#   scripts/phone.sh ctl …   run ferryctl against the same throw-away profile
set -euo pipefail
cd "$(dirname "$0")/.."
WIN() { (cd /mnt/c && cmd.exe /c "echo $1" 2>/dev/null | tr -d '\r'); }
TEST="$(wslpath "$(WIN %TEMP%)")/ferry-test"
mkdir -p "$TEST/data" "$TEST/phone"
case "${1:-ls}" in
  in) touch "$TEST/phone/.connected"; echo "plugged in" ;;
  out) rm -f "$TEST/phone/.connected"; echo "unplugged" ;;
  wifi)
    if [ "${2:-on}" = on ]; then touch "$TEST/phone/.wifi"; else rm -f "$TEST/phone/.wifi"; fi
    echo "wifi ${2:-on}" ;;
  restart) rm -f "$TEST/phone/.tcpip" "$TEST/phone/.linked"; echo "restarted" ;;
  ls) (cd "$TEST/phone/storage/emulated/0" 2>/dev/null && find Music Podcasts -type f 2>/dev/null | sort) || true ;;
  ctl)
    shift
    REAL_TOOLS="$(wslpath "$(WIN %LOCALAPPDATA%)")/Ferry/tools"
    export FERRY_DATA_DIR="$TEST/data" FERRY_ADB="$TEST/fake-adb.exe" FAKE_PHONE_DIR="$TEST/phone"
    export FERRY_TOOLS_DIR="$REAL_TOOLS"
    export WSLENV="FERRY_DATA_DIR/p:FERRY_ADB/p:FAKE_PHONE_DIR/p:FERRY_TOOLS_DIR/p"
    cd "$TEST" && ./ferryctl.exe "$@" | tr -d '\r'
    ;;
  *) echo "usage: phone.sh in|out|wifi on|off|restart|ls|ctl …" >&2; exit 2 ;;
esac
