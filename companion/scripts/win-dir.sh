#!/usr/bin/env bash
# Print the WSL path of Ferry's install folder on Windows
# (%LOCALAPPDATA%\Programs\Ferry).
set -euo pipefail
LOCALAPPDATA_WIN="$(cd /mnt/c && cmd.exe /c 'echo %LOCALAPPDATA%' 2>/dev/null | tr -d '\r')"
echo "$(wslpath "$LOCALAPPDATA_WIN")/Programs/Ferry"
