#!/usr/bin/env bash
# Scroll at screenshot coordinates in Ferry's window (negative = down).
#   scripts/wheel.sh X Y [NOTCHES]
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
cd /mnt/c
powershell.exe -NoProfile -ExecutionPolicy Bypass \
  -File "$(wslpath -w "$HERE/wheel.ps1")" -X "$1" -Y "$2" -Notches "${3:--3}" | tr -d '\r'
