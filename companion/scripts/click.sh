#!/usr/bin/env bash
# Click (or with "move", just hover) at screenshot coordinates in Ferry's window.
#   scripts/click.sh X Y [move]
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
EXTRA=()
[ "${3:-}" = move ] && EXTRA=(-MoveOnly)
cd /mnt/c
powershell.exe -NoProfile -ExecutionPolicy Bypass \
  -File "$(wslpath -w "$HERE/click.ps1")" -X "$1" -Y "$2" "${EXTRA[@]}" | tr -d '\r'
