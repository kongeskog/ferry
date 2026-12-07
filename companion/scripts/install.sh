#!/usr/bin/env bash
# Build the optimised app, put it in %LOCALAPPDATA%\Programs\Ferry and add a
# "Ferry" entry to the Windows Start menu. Run again to update: a running
# copy is closed first.
set -euo pipefail
cd "$(dirname "$0")/.."

scripts/dev.sh release no-run

EXE_WIN="$(wslpath -w "$(scripts/win-dir.sh)/ferry.exe")"
cd /mnt/c
powershell.exe -NoProfile -Command "
  \$link = Join-Path ([Environment]::GetFolderPath('Programs')) 'Ferry.lnk'
  \$shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut(\$link)
  \$shortcut.TargetPath = '$EXE_WIN'
  \$shortcut.WorkingDirectory = Split-Path '$EXE_WIN'
  \$shortcut.Description = 'Podcasts and audio for the Mudita Kompakt'
  \$shortcut.Save()
  Write-Output \"Start menu shortcut: \$link\"
" | tr -d '\r'
