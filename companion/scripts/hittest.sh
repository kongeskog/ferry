#!/usr/bin/env bash
# What a real click at screenshot coordinates X Y would hit: "client" means
# the app's own controls get it, "caption" means Windows drags the window.
#   scripts/hittest.sh X Y
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
cd /mnt/c
powershell.exe -NoProfile -ExecutionPolicy Bypass \
  -File "$(wslpath -w "$HERE/hittest.ps1")" -X "$1" -Y "$2" | tr -d '\r'
