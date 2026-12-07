#!/usr/bin/env bash
# Type into Ferry's window without the real keyboard.
#   scripts/type.sh "text" [enter]
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
EXTRA=()
[ "${2:-}" = enter ] && EXTRA=(-Enter)
cd /mnt/c
powershell.exe -NoProfile -ExecutionPolicy Bypass \
  -File "$(wslpath -w "$HERE/type.ps1")" -Text "$1" "${EXTRA[@]}" | tr -d '\r'
